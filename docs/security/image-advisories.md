# Image advisories: triage of the ingest image and the web image

Status: the triage covers the advisory data of 26 November 2026 and, for
the programs of the entrypoint, of 27 November 2026 (the triage snapshot).
The Go modules and the static C libraries of
`tesla/fleet-telemetry:v0.10.2` use the advisory data of 6 December 2026. The reviewed ignore files
`docs/security/osv-scanner-tesla-fleet-telemetry.toml` and
`docs/security/osv-scanner-debian.toml` record the decisions of this
document for the ingest image in `mise run vuln`. Each ignore entry expires
on its date ("Ignore files and deployment facts"). The web image
(`webapp/Dockerfile`) has the same base image and its own ignore file,
`docs/security/osv-scanner-web-debian.toml`; the section "Web image"
states which Debian 13 decisions apply to it and why. The web decisions for
gcc-14 use the advisory data of 28 November 2026. The Debian 13
openssl groups use the advisory data of 6 December 2026. The glibc groups
of both images use the advisory data of 9 December 2026.

## Owner summary

**What is exposed.** The service has one public port: container port 4443
behind the Railway TCP proxy. Other services in the Railway project can
also reach this port over the private network. `fleet-telemetry` asks for
a client certificate from Tesla's vehicle CA in the TLS handshake and
closes the connection before it reads one HTTP byte when the certificate
does not verify. The metrics port 9090 listens on `127.0.0.1` only, so it
is not reachable from outside the container. The profiler and the status
port are off.

**What is not exposed.** All 6 advisory groups of the Go modules in
`/fleet-telemetry` are "not affected" in this deployment. 5 of them do not
affect the deployed code paths, and one is a false positive:

| Class | Groups | Meaning |
| ----- | ------ | ------- |
| M | 2 | Module only: the binary does not import the vulnerable package. |
| P | 1 | The package is imported, but the vulnerable symbol is not called. |
| C | 2 | The symbol is called, but the vulnerable condition does not occur (client-only behaviour; auto-instrumentation that is not attached). |
| F | 1 | False positive (GO-2026-5553). |

The 67 Debian 12 advisories of the upstream image are not in the
production image, because the Dockerfile copies only the binary.

**What the build fixes.** The Debian 13 base image `debian:trixie-slim` has 27
advisory groups with a Debian fix (libzstd DSA-6657-1, shadow DSA-6661-1,
openssl DSA-6682-1, glibc DSA-6693-1). Debian published the fixes after the newest base image. The Dockerfile
runs `apt-get upgrade`, so each Railway build installs them. A running
service has a fix only after a build that installed it; the build log of
the release shows this (STACK.md §15). 51 Debian 13 groups have no Debian fix; they
are accepted as a group with a reassessment rule. 10 of them are in
libraries that the server process loads (glibc, libstdc++, libgcc).

**Known exploited.** No compared CVE is in the CISA Known Exploited
Vulnerabilities catalog (version 2026.12.08, 1815 entries; 0 matches).
Compared on 9 December 2026: the CVE IDs of the image scans of
`tesla/fleet-telemetry:v0.10.2` (64) and `debian:trixie-slim` (100)
without ignore files, the CVE IDs of the entries of the three ignore
files with the OSV aliases (78), and the 49 CVE IDs that OSV lists for
the static C libraries (see "Static C libraries"); 163 distinct IDs.

**Needs action.** None.

**Decisions for the owner.**

1. Accept the residual risk: the internet-facing binary carries Go
   modules and static C libraries with known advisories. The protection depends on mTLS, on
   the dispatcher configuration, and on the loopback listeners. A holder
   of a valid Tesla vehicle certificate passes mTLS. A check fails when
   the configuration breaks one of these facts ("Ignore files and
   deployment facts").

## Scope, sources, and method

| Item | Value |
| ---- | ----- |
| Upstream image | `tesla/fleet-telemetry:v0.10.2`, linux/amd64 digest `sha256:2e0204e2b56c1c739185d0638db824bc9f8661f367c05701a15e418afd9eb93b`, created 2026-12-01 |
| Upstream source | tag `v0.10.2` = commit [`012d543`](https://github.com/teslamotors/fleet-telemetry/tree/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d). On 6 December 2026, upstream `main` is at the same commit. |
| Binary | `/fleet-telemetry`, SHA-256 `8e9460e8cf49a6e5faf0f219dc1ff7318ae7449dcbd20d49974c42b64903c066`, Go 1.27.4, `CGO_ENABLED=1`, linux/amd64 |
| Base image | `debian:trixie-slim`, linux/amd64 digest `sha256:ab3b3c8c5159eebfca4376430132d53c4d425f869c765ecbe47177a030da575d`. This is the same image as `trixie-20261123-slim`, the newest dated tag. Debian 13.8. |
| Scanner | osv-scanner 2.7.1 (commit `02f96a4`), through `mise run vuln` |
| Call-graph check | govulncheck v1.10.0, vulnerability database of 2026-12-04 |
| Known exploited list | CISA KEV JSON feed, catalog version 2026.12.08 |

Counts of the scan without ignore files:

- `tesla/fleet-telemetry:v0.10.2`: the table shows 82 advisories. These
  are 6 Go alias groups (8 IDs) in `/fleet-telemetry`, plus 76 Debian 12
  group rows. The distroless image has one dpkg status file for each
  binary package, and the table counts a group once for each file: gcc-12
  appears four times. The Debian 12 rows contain 67 distinct IDs. More
  Debian 12 rows have the urgency "unimportant" and are hidden.
- `debian:trixie-slim`: the table shows 88 advisories. These are 78
  distinct groups; the table counts the 5 util-linux groups three times,
  once for each util-linux version string. 28 more groups have the Debian
  urgency "unimportant". osv-scanner hides them, and they do not fail the
  scan.

### Call-graph analysis (govulncheck)

govulncheck reports three levels: a called symbol, an imported package
without a called symbol, and a required module without an imported
package. The source mode builds a call graph from `main`. The binary mode
reads the symbols that the linker kept.

Commands, in an isolated scratch directory with a checkout of tag
`v0.10.2`:

```sh
go install golang.org/x/vuln/cmd/govulncheck@latest   # v1.10.0
# Source mode. pebbe/zmq4 needs zmq.h for type checking: a pkg-config
# shim gives the include path of zmq.h from libzmq tag v4.3.5.
CGO_ENABLED=1 PKG_CONFIG=<shim> govulncheck -C <checkout> -show verbose ./cmd/...
CGO_ENABLED=1 PKG_CONFIG=<shim> govulncheck -C <checkout> -format json ./cmd/...
# Binary mode on the binary from the image layer.
govulncheck -mode=binary -show verbose <extracted>/fleet-telemetry
```

Results:

| Mode | Called symbol | Imported package only | Required module only |
| ---- | ------------- | --------------------- | -------------------- |
| Source (`./cmd/...`) | 2 | 1 | 2 |
| Binary | 2 | 1 | 2 |

Limitations:

- The source mode ran for darwin/arm64, the host platform. A cross
  analysis for linux/amd64 needs a Linux C tool chain for cgo, and none is
  available. The binary mode on the real linux/amd64 binary is the cross
  check. Both modes give the same groups at the same levels.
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
   forbid any `INGEST_` service variable (`docs/ingest-release.md`).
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
   and `crypto/x509` process peer bytes. govulncheck found no standard
   library advisory for Go 1.27.4.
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
   `records`.

## Decision classes

- **M (not affected):** module only. The binary does not import the
  package that contains the vulnerable code.
- **P (not affected):** the package is imported, but govulncheck finds no
  call of a vulnerable symbol.
- **D (not affected while the premise holds):** vulnerable symbols are
  reachable only through a dispatcher that this deployment does not
  configure (fact 5). A check fails when the premise breaks.
- **C (not affected):** the code is called, but the vulnerable condition
  does not occur, with evidence from the source.
- **F (false positive):** the advisory does not apply to the deployed
  version.
- **Fixed in build:** the build installs the fixed version.
- **Accepted:** no fix exists. A compensating control and a reassessment
  rule apply.
- **Needs action:** a fix is due. No ignore entry is allowed.

The KEV column shows "no" when the catalog version 2026.12.08 does not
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

### github.com/gorilla/websocket

v1.5.3. The vehicle connection uses this module in the server role.

| ID (aliases) | Severity | KEV | Reachability and evidence | Decision |
| ------------ | -------- | --- | ------------------------- | -------- |
| GO-2026-6278 (GHSA-w67g-5rqw-f597) | not rated | no CVE | The advisory is about the weak random source of the WebSocket mask key. `Upgrader.Upgrade` and `Conn.ReadMessage` are called on the vehicle path ([`server.go#L211`](https://github.com/teslamotors/fleet-telemetry/blob/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d/server/streaming/server.go#L211), [`socket.go#L200`](https://github.com/teslamotors/fleet-telemetry/blob/012d543829d47f28ed1c3bedeef25bd2c1a3cd8d/server/streaming/socket.go#L200)). Only a client makes mask keys: `newMaskKey` is called only when `!c.isServer` ([websocket v1.5.3 `conn.go#L430-L436`, `#L603-L606`](https://github.com/gorilla/websocket/blob/v1.5.3/conn.go#L430-L436)), and `Upgrader` creates the connection with `isServer` true ([`server.go#L204`](https://github.com/gorilla/websocket/blob/v1.5.3/server.go#L204)). The client role (`Dialer.Dial`) is used only by the MQTT WebSocket transport (fact 5). The connection is also inside TLS. | C |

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
| ELF `_init` | `OPENSSL_cpuid_setup` of OpenSSL 3.5.8: CPU feature detection. It reads the environment variable `OPENSSL_ia32cap` (`getenv`), parses it with `ossl_strtouint64`, and runs `OPENSSL_ia32_cpuid` (the `CPUID` instruction). | The process environment and the CPU. No network input. The environment comes from the Railway service variables; no file of this repository sets `OPENSSL_ia32cap`. | `_init` at `0x408000` calls `OPENSSL_cpuid_setup`; its only calls are `getenv@plt`, `ossl_strtouint64`, and `OPENSSL_ia32_cpuid`. OpenSSL 3.5.8 [`crypto/cpuid.c#L94-L171`](https://github.com/openssl/openssl/blob/openssl-3.5.8/crypto/cpuid.c#L94-L171). None of the 27 OSV records for OpenSSL 3.5.8 contains `cpuid` or `ia32cap` in its summary or details. |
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
| OpenSSL 3.5.8 | `f4dc4d5` (tag `openssl-3.5.8`) | 27 (27 CVE IDs) | Not affected while the `kafka` dispatcher is not configured (class D). The records were not compared one by one. |
| libcurl 8.22.0 | `0134682` (tag `curl-8_22_0`) | 21 (21 CVE IDs) | Class D, as above. Not compared one by one. |
| zlib 1.3.2 | `da607da` (tag `v1.3.2`) | 1 (CVE-2026-85091) | Not affected: the fault is in `gzwrite`, and the gzip file functions are not linked (no `gzwrite.o`, no `gzwrite` symbol). |
| zstd 1.5.7 | `f8745da` (tag `v1.5.7`) | 0 | No record. |
| lz4 1.9.4 | `5ff8396` (tag `v1.9.4`) | 0 | No record. |
| librdkafka 2.16.0 | `c6c9973` (tag `v2.16.0`) | 0 | No record. Class D. |
| libzmq 4.3.5 | `622fc6d` (tag `v4.3.5`) | 0 | No record. |
| SHA-1 (libzmq copy) | none of its own | not applicable | A file of the libzmq repository, covered by the libzmq 4.3.5 query. Reachable only through the WebSocket transport, which is not configured. |
| libsodium 1.0.22 | `77e1ce5` (tag `1.0.22-RELEASE`) | 0 | Not linked (see above). |

An empty OSV answer does not prove that no vulnerability exists. The 49
CVE IDs of these records are not in the CISA KEV catalog 2026.12.08. The
OpenSSL and curl records are not compared one by one, because the code is
not reachable in this deployment; the dispatcher check of the deployment
test guards this decision. Compare them before any change enables the `kafka`
dispatcher.

STACK.md §13 records this surface as a gap without a scanner.

## Debian 12 packages of the upstream image

The upstream image is based on `gcr.io/distroless/cc-debian12`. The scan
finds 67 Debian 12 advisories in 5 source packages: `ca-certificates`
(1), `gcc-12` (7), `glibc` (35), `openssl` (21), and `tzdata` (3).

Decision: **not in the production image.** Evidence: the production
`Dockerfile` copies only `/fleet-telemetry` from the stage `upstream`
(fact 1). The production base is Debian 13, and its packages are triaged
below. One `PackageOverrides` entry with `ecosystem = "Debian:12"`
ignores these advisories in the upstream image scan only. The `vuln` task
fails when the Dockerfile copies another file between stages.

## Debian 13 base

The production image is `debian:trixie-slim` with `ca-certificates` and
`libstdc++6`. `libstdc++6` is already in the base image.

### Fixed in the build

| Source package | Groups | Fixed version | Evidence |
| -------------- | ------ | ------------- | -------- |
| libzstd | DEBIAN-CVE-2026-124851, DSA-6657-1 (24 November 2026) | 1.5.7+dfsg-1+deb13u1 | `trixie-security` Packages index of 26 November 2026 lists `libzstd1` 1.5.7+dfsg-1+deb13u1. |
| shadow | DEBIAN-CVE-2026-135901, DSA-6661-1 (25 November 2026) | 1:4.17.4-2+deb13u1 | The same index lists `passwd` and `login.defs` 1:4.17.4-2+deb13u1. |
| openssl | DEBIAN-CVE-2026-35190, -84785, -84786, -88822, -88823, -95691, -95692, -107493, -107494, -107496, -120666, -121482, -124709, DSA-6682-1 (4 December 2026) | 3.5.10-1~deb13u1 | `trixie-security` Packages index of 6 December 2026 lists `libssl3t64`, `openssl`, and `openssl-provider-legacy` 3.5.10-1~deb13u1. The OSV `Debian:13` ranges of the 13 DEBIAN-CVE groups have the `fixed` event 3.5.10-1~deb13u1. The running services do not load the Debian OpenSSL (see below). |
| glibc | DEBIAN-CVE-2026-84243, -100290, -115819, -121757, -121758, -124024, -126765, -136270, DSA-6693-1 (8 December 2026) | 2.41-12+deb13u6 | `trixie-security` Packages index of 9 December 2026 (Release file 03:17 UTC; SHA-256 of `Packages.xz` checked against it) lists `libc6` and `libc-bin` 2.41-12+deb13u6. The OSV `Debian:13` ranges of the 8 DEBIAN-CVE groups and of DSA-6693-1 have the `fixed` event 2.41-12+deb13u6. The base image has 2.41-12+deb13u5. A local build of both Dockerfiles for linux/amd64 on 9 December 2026 installed 2.41-12+deb13u6 (`/var/lib/dpkg/status` of the built images). |

No newer base image contains these fixes: `trixie-slim` has the same
digest as `trixie-20261123-slim` (index digest `sha256:8aa5a7bf…`
on 9 December 2026), and the advisories are from 24 and
25 November and 4 and 8 December. The base image lists `trixie-security` in
`/etc/apt/sources.list.d/debian.sources`. The Dockerfile therefore runs
`apt-get upgrade` after `apt-get update`.

Trade-off: the build installs the security fixes of the build date, so
two builds of the same commit can differ. The base tag stays
`debian:trixie-slim`; a digest pin or an apt snapshot gives a repeatable
build, but holds back every security fix until the next pin update. The
built image is not scanned (STACK.md §13). The post-release check reads
the build log (STACK.md §15).

The scan reads the `FROM` image, not the built image, so these 27 groups
stay in the scan result. Their ignore entries have the reason "fixed in
the build".

### No Debian fix: accepted as a group

51 groups have no fix in Debian 13 in the triage snapshot (for openssl:
in the advisory data of 6 December 2026; for sqlite3: of 7 December 2026;
for glibc: of 9 December 2026). Decision:
**accepted.** The only network input to the service is the mTLS port, and
the running service does not execute the affected package tools.

Loaded by the running server process and by `ingest` (10 groups).
`ingest` (Rust; PID 1 under Docker, PID 2 under the init of Railway) runs in the same image. Premise
(checked): it links only glibc (`libc.so.6`, `libm.so.6`, the ELF
interpreter) and `libgcc_s.so.1` (gcc-14), the packages of this table;
the C code of `aws-lc-sys` is linked statically. This is the expected
result for the Rust target `x86_64-unknown-linux-gnu`. The CI job
`image-check` fails when `ldd` of `/usr/local/bin/ingest` in the built
image lists another library.

| Source package | Groups (max score) |
| -------------- | ------------------ |
| glibc (`libc6`) | DEBIAN-CVE-2026-145112 (3.7), -146837 (7.0), -146838 (not rated) |
| gcc-14 (`libstdc++6`, `libgcc-s1`) | DEBIAN-CVE-2026-95619 (7.7), -102010 (7.0), -114690 (6.2), -114691 (5.9), -115455 (6.5), -115456 (3.7), -125709 (4.2) |

The three glibc groups, with the dynamic imports of each object that a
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
packages (36 groups). Besides its shell builtins, the entrypoint runs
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
| perl | DEBIAN-CVE-2026-9538 (7.5), -15534 (5.7), -40558 (not rated), -82560 (7.5) |
| shadow | DEBIAN-CVE-2024-56433 (3.6) |
| sqlite3 | DEBIAN-CVE-2026-50812 (5.5), -50813 (6.1), -119371 (6.8), -119372 (6.8), -119373 (8.5), -119374 (8.5), -119375 (6.8), -119376 (6.8), -119377 (3.3), -119378 (6.8), -119379 (8.5), -119586 (8.5), -119591 (6.8), -145576 (3.3), -145577 (2.5) |
| systemd | DEBIAN-CVE-2026-15059 (5.5), -16742 (6.7) |
| tar | DEBIAN-CVE-2026-5704 (5.5), -18477 (4.4), -18508 (4.4) |

The Go server does not use the Debian OpenSSL: it uses Go `crypto/tls`,
and `libssl` is not in its `NEEDED` list. The binary carries its own
static OpenSSL 3.5.8 for librdkafka. Of that code, only the CPU feature
detection `OPENSSL_cpuid_setup` runs in the deployed configuration, at
each start (see "Static C libraries").

Reassessment rule:

- The ignore entries expire on 2027-01-25. Then `vuln` fails. Repeat the
  scan without the Debian ignore file, and record the new state.
- When Debian publishes a fix for a group of glibc or gcc-14 (loaded by the
  server), start a rebuild of the ingest image. `apt-get upgrade` installs
  the fix. A build can reuse a cached layer of the `apt-get` step, so the
  build log must show that the step ran. The ignore entry does not show
  that a fix appeared; this gap lasts until the expiry date.
- When `ingest` loads another library (the `ldd` check of the CI job
  `image-check` fails), repeat the split above for that library.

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
  address: the custom domain `tesla.calmdonut.com`. The Railway edge ends
  TLS and forwards HTTP to the container. The service has no TCP proxy.
  The server parses each request with hyper (Rust); no Debian library
  parses request bytes. Without a session (`crates/server/src/app.rs`,
  the session guard of `crates/server/src/auth/mod.rs`): `GET /health`;
  `GET /robots.txt`; the files under `/assets/`; `index.html` (the SPA
  with the login page) for each other `GET` or `HEAD` path; `GET`,
  `POST`, and `DELETE` of `/api/v1/session`; a 401 problem for
  `/api/v1/battery`; a 404 problem for each other `/api` path; and a 405
  problem for each other method. The server also connects to Neon and,
  when configured, to the fixed spot-price origin (ADR 0023). The glibc
  function `getaddrinfo` resolves their host names. The process environment
  comes from the image `ENV` lines and the Railway service variables. An
  HTTP request cannot set a process environment variable: the server
  spawns no process (no `std::process::Command` in `crates/server/src`);
  `std::env::set_var` is `unsafe` in edition 2024 and the workspace
  forbids unsafe code (`unsafe_code = "forbid"`); and the binary imports
  no `setenv`, `putenv`, `unsetenv`, or `clearenv` (checked with W5).
- **W5. Imported glibc functions (checked).** The server does not import
  the glibc entry points of the faulty code: no `regcomp`, `regexec`, or
  GNU `re_*` function; no `rpmatch`, which compiles a regular expression
  inside glibc; no `glob` or `wordexp`; no `iconv` function; no
  wide `scanf` function; no `gettext` function, `bindtextdomain`,
  `bind_textdomain_codeset`, or `textdomain`; no `catopen` or `catgets`;
  no `wcrtomb`, `wcsrtombs`, or `wcsnrtombs`, also not their `__*_chk`
  variants; and no `setlocale`, `newlocale`, or `uselocale`. It also
  imports no function that changes the environment (W4). The table
  `faulty_imports` of `scripts/image-check-web.sh` holds these functions,
  with the advisory ID as the key of a row. Each entry of
  `osv-scanner-web-debian.toml` that rests on W5 (an accepted glibc entry,
  or an entry with W5 in its reason) needs a row with its ID. The check
  reads each entry as a whole and fails on a line of another TOML syntax.

Decisions for the web image, by group of the "Debian 13 base" section:

| Groups | Decision for the web image | Reason |
| ------ | -------------------------- | ------ |
| Fixed in the build (27) | Applies | The same `apt-get upgrade` line; the same build-log check after a release. |
| util-linux, run by the entrypoint (5) | Applies, not affected | The web image runs no entrypoint and no util-linux program (W2). |
| On disk only (36) | Applies, not affected | The server does not execute these programs or load these libraries (W2, W3). |
| gcc-14 (7) | Accepted, not affected | Each fault is in libstdc++. The server loads only `libgcc_s` of gcc-14 (W3). |
| glibc (3) | Accepted, not affected | The server loads glibc, but no input reaches the faulty function (W4, W5; table below). |

The glibc and gcc-14 decisions do not rest on the network exposure. The
gcc-14 decisions use the advisory data of 28 November 2026, and the glibc
decisions the advisory data of 9 December 2026: no group in this table has
a fix in Debian 13 (OSV `Debian:13` ranges have no `fixed` event).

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
- The 3 glibc advisories are not in the DNS resolver. A forged DNS answer
  to `getaddrinfo` does not reach them.

`osv-scanner-web-debian.toml` holds one entry for each of these 78
groups, with the reason of its web decision and the expiry of the
ingest entry (2027-01-25). The web image does not extend an expiry.

Reassessment (ADR 0010, decision 9): when Debian publishes a fix (a
rebuild installs it), when CISA KEV lists a CVE, when W3 or W5 breaks
(the CI job `image-check` fails), when the base image or the linking of
the server changes, or at the expiry date.

## Ignore files and deployment facts

- `docs/security/osv-scanner-tesla-fleet-telemetry.toml`: 6 entries
  (one for each Go group; osv-scanner also ignores the aliases) and the
  Debian 12 package override. Expiry 2027-02-24.
- `docs/security/osv-scanner-debian.toml`: 78 entries, one for each
  gating Debian 13 group, for the ingest image. Expiry 2027-01-25.
- `docs/security/osv-scanner-web-debian.toml`: the same 78 groups for the
  web image, with the reasons of the "Web image" decisions. Expiry
  2027-01-25. The 10 accepted glibc and gcc-14 entries rest on W3, W4,
  and W5.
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
| 6: no status port, no profiler | `vuln`: `jq` check |
| 8: one JSON value, no repeated key, lowercase keys | `vuln`: `jq` check |
| Entrypoint runs only `rm`, `chown`, `setpriv` as root | `vuln`: git blob ID pin of `ingest/entrypoint.sh` |
| No `USER` line; `ingest` as user 10001 | `deployment.rs`, `the_image_copies_the_files_to_the_paths_of_the_settings`; `image-check` |
| `ingest` loads only glibc and `libgcc_s` | `image-check` (`ldd`) |
| W1: the web image takes only the server binary and the SPA files from its builder stages | `vuln`: the stage copies of `webapp/Dockerfile` |
| W1: the web runtime image is the base image of the ingest image | `crates/server/tests/deployment.rs`, `the_images_and_tools_are_the_pinned_versions` |
| W2: the server is the only process, as user 10001 | `crates/server/tests/deployment.rs`, `the_image_runs_the_release_server_as_user_10001`; `image-check` (`scripts/image-check-web.sh`) |
| W3: the server loads only glibc and `libgcc_s` | `image-check` (`ldd`, `scripts/image-check-web.sh`) |
| W4: the custom domain, no TCP proxy | `crates/server/tests/deployment.rs`, `the_settings_table_of_stack_md_holds_the_same_values` (the STACK.md table; the lead sets the values by hand). No check reads the Railway settings. The glibc and gcc-14 decisions do not rest on this fact. |
| W5: the server imports none of the faulty glibc functions | `image-check` (`nm -D`, `scripts/image-check-web.sh`); `scripts/image-check-web-test.sh` in `checks`: the import check with symbol-name fixtures, and a row of `faulty_imports` for each entry of `osv-scanner-web-debian.toml` that rests on W5 |

## `vuln` and `verify`

In the triage snapshot, `vuln` exits with 0 with the ignore files (about
54 s, about 67 MB of image downloads). Decision: `vuln` stays a separate
required check and does not join `verify`. Evidence:

- New gating advisories arrive often. The OSV publication date is a proxy
  for the day on which a finding first appears in the scan. Publication
  dates of the 78 gating Debian 13 groups (OSV, 9 December 2026): 10 in
  December 2026 (until the 8th), 26 in November, 16 in October, and 26
  before October. The 52 groups since October arrived on 14 different days
  between 30 October and 8 December, and 15 of them after the base image of
  23 November. For the
  Go groups: 8 in October 2026.
- In `verify`, each new advisory would fail the check for every open
  change, also a change that does not touch the image. Each new ignore
  entry is a security decision with independent review. The result would
  be about two blocked merges each week, mostly for packages that the
  service does not load.
- `cargo deny --locked check` in `verify` has the same kind of network
  dependency, but the 56 locked crates get new advisories much less
  often.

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

1. `mise run vuln` (needs the network). Expected on 9 December 2026:
   exit 0; "Filtered 8 vulnerabilities" for the upstream image and
   "Filtered 175 vulnerabilities" for each of the two Debian scans
   (ingest and web).
2. Raw counts: run `osv-scanner scan image --archive <tar>` without
   `--config` on the archive that `crane pull --platform linux/amd64`
   writes. Expected on 9 December 2026: 82 and 88 in the summary lines.
3. Call graph: the govulncheck commands above, on a checkout of tag
   `v0.10.2` in a scratch directory.
4. KEV: download
   `https://www.cisa.gov/sites/default/files/feeds/known_exploited_vulnerabilities.json`,
   collect the CVE IDs and the `upstream` CVE IDs of the osv-scanner JSON
   output and of the OSV records of the ignore entries, add the CVE IDs
   of the OSV commit queries for the static C libraries (49 IDs), and
   intersect with `.vulnerabilities[].cveID` of the catalog (163 distinct
   IDs on 9 December 2026).
5. Static C libraries: `POST https://api.osv.dev/v1/query` with
   `{"commit": "<release commit>"}` for each release commit of the table
   in "Static C libraries". Versions in the binary: search the binary for
   the version strings, and read `ZSTD_versionNumber`,
   `LZ4_versionNumber`, and `zmq_version` with `go tool objdump`.
