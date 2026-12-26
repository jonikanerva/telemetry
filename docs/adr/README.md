# Architecture decision records

These records explain why decisions were made. Older records preserve
the assumptions of their time. For current commands start with
[installation](../installation.md) or [maintenance](../maintenance.md).
A decision made by one operator grants no permissions in another
installation.

## Service and data

| Record | Current relevance |
| --- | --- |
| [0001 Ingestion architecture](0001-ingestion-architecture.md) | TCP gate, child process, buffering, and recovery |
| [0002 Raw storage model](0002-raw-storage-model.md) | Tables, identity, roles, and privileges. See 0017 and 0019 for current test setup. |
| [0010 Web architecture](0010-web-architecture.md) | Server, frontend, contract, and image boundaries |
| [0013 Battery view](0013-battery-view-derivation.md) | Derivation and read budgets |
| [0017 Local test PostgreSQL](0017-local-test-postgres.md) | Isolated tests and selection of the Neon test target |
| [0019 PostgreSQL 19](0019-postgresql-19.md) | Major version and the historical data move |
| [0020 Agent token and snapshot](0020-agent-token-and-vehicle-snapshot.md) | Three read-only routes. See 0024 for browser sign-in. |
| [0022 Drive positions](0022-drive-positions.md) | One verified drive per location query, and the names of its ends |
| [0023 Charging prices](0023-home-charging-prices.md) | Spot Price integration and privacy boundaries |
| [0024 Owner passkeys](0024-owner-passkeys.md) | Current sign-in, QR approval, recovery, and durable sessions |

## Security, dependencies, and operations

| Record | Current relevance |
| --- | --- |
| [0003 Web access control](0003-web-access-control.md) | Historical password decision, superseded by 0024 |
| [0004 Lead authority](0004-lead-authority.md) | Historical grants for the original installation, amended by 0018 and 0019 |
| [0005 Vulnerability scan scope](0005-vulnerability-scan-scope.md) | Scan coverage and required manual comparisons |
| [0006 Dependency age](0006-dependency-release-age.md) | Release-age policy |
| [0009 Stack profile](0009-profile-scope.md) | Which rules apply to each service |
| [0011 Gitleaks](0011-gitleaks-brotli-decoder.md) | Archive scanning decision and limits |
| [0012 Sessions and login](0012-web-sessions-and-login.md) | Cookie and origin rules still apply. Read 0024 for storage, limits, and passkeys. |
| [0018 Tesla usage](0018-tesla-usage-budget.md) | Historical budget assumptions. Decide your own limits before sending a vehicle configuration. |

## Superseded process and test decisions

The current [doctrine](../../DOCTRINE.md) and [stack](../../STACK.md)
govern maintainer work.

- [0007 Codex review](0007-codex-second-review.md)
- [0008 Verification environments](0008-verification-environments.md)
- [0015 Firefox workaround](0015-firefox-aria-reflection-workaround.md)
- [0016 Proportionate delivery](0016-proportionate-delivery.md)
- [0021 Coding agent providers](0021-coding-agent-providers.md)
