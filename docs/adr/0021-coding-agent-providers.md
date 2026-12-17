# ADR 0021: Equal access for the coding agents of four model providers

- Status: Superseded by DOCTRINE.md (agent-setup lean doctrine, 2026-12-10).
  The agent process of this repository is now in `DOCTRINE.md`.
- Previous status: Accepted.
- Date: 7 December 2026.
- Deciders: the owner (the decision and the answers to the open points
  of the PR, 7 December 2026, given to the lead in chat).
- Scope: the access of the owner's coding agents to this repository and
  its systems, and the data flow from these agents to their model
  providers. Supersedes in part ADR 0007 (decision 5 below). The data
  flows of the product at run time do not change.

## Context

- ADR 0007 let the lead ask Codex for a read-only second review of a
  single security-critical PR. Codex got no secret and no production
  data.
- The owner uses coding agents of several model providers. The owner puts
  all these providers on the same line.
- An agent sends what it reads to the provider of its model: code, logs,
  and query results. When a task needs it, these can hold location, VIN,
  and signal values.

## Decision

1. The coding agents of these four model providers get the same access as
   Claude Code:
   1. OpenAI (Codex).
   2. Anthropic (Claude: Opus, Fable).
   3. Google (Antigravity, Gemini).
   4. xAI, Cursor, and SpaceX (Grok, also through Cursor). The owner
      states that Grok, Cursor, xAI, and SpaceX are one company, because
      SpaceX owns Cursor. The lead did not verify this statement. Cursor
      is a recipient of the data of decision 3.
2. The access covers the code, the rules for the handling of secrets, the
   test database, the Railway checks, and production data.
3. What an agent reads goes to the provider of the model of that agent.
   This includes location, VIN, and signal values when a task needs them.
4. The general rules stay the same for each agent. An agent never prints
   or reads a secret file, such as `.env*`. An agent loads a URL only in
   the shell. Access to the production database is read-only. No secret
   goes into a task brief, the repository, an image, or a log.
5. The limit of ADR 0007 to a read-only second review of a single
   security-critical PR ends. The rule of ADR 0007 that Codex gets no
   secret and no production data ends.
6. A review by a coding agent of another provider counts as the
   independent review of `DOCTRINE.md` P9 and `CLAUDE.md`. The review
   still needs a separate context.

At the time, the only agent contract was `CLAUDE.md`. The current
contracts are [AGENTS.md](../../AGENTS.md) and [CLAUDE.md](../../CLAUDE.md).
Historical permissions do not transfer to another installation.

## Key alternatives

Not recorded with the decision.

## Consequences

- Location, VIN, and signal values can go to OpenAI, Anthropic, Google,
  and xAI with Cursor and SpaceX when a task shows them to an agent. The product does not control
  the retention at these providers.
- `VISION.md` ("Persistence and Privacy Posture") lists this flow as an
  allowed flow. It is a different flow from the answers to the owner's
  selected reader (ADR 0020), which hold no coordinates and no VIN.
- The lead can give a task to an agent of any of the four providers with
  the same access, so a task does not need a separate data rule for each
  provider.

## Cost of reversal

Low for the documents and the rules. Data that an agent already sent to a
provider cannot be recalled.

## Reassessment

No condition was recorded with the decision.
