# Lane: generic HTTP core
Branches: `adapters/http-common` (step 1), `adapters/http-json` (steps 2-4, made from step 1).
Status: BUILT

## Brief
Goal: one generic HTTP core that business-system and later GraphQL, gRPC and WebSocket
packages build on (WANT: business systems as profiles; rules.md 11, 13, 14).
1. `kyubi-http-common`, no request or answer format in it: secrets by reference only (never
   inline, never in Debug or errors), Basic, Bearer, API key (header/query), OAuth2 client
   credentials (cached token, renewed before expiry and once after 401), mTLS; templates safe
   per position (path segment, query, header, body); cursor/offset/page/Link paging as one
   bounded walk; retry only for transient classes (refused connection, 429/503 with
   Retry-After), bounded; rate limit; every limit from a settings TOML. Small, stable API.
2. `native-http-json-write` becomes the generic HTTP core on it: every verb, templates, auth,
   paging, retry, rate limit; first-form profiles keep working; writes stay behind the
   approved-command gateway.
3. Update-or-create by a key the profile names (idempotent when re-sent); a link step from the
   ids earlier calls returned; polling with change detection by key and digest, bounded state,
   interval from settings.
4. openMAINT as a data profile only over the core (TOML); `native-rest-business` stays the
   reader; no vendor names in generic code (architecture test); tests against a CMDBuild v3
   stand-in: upsert, link, hostile input, what breaks.
What breaks: load (many pages, many requests, in-flight cap); far side fails (refused, 5xx,
silent, broken TLS, expired token); hostile input (huge bodies/headers, malformed Link, other
host, injection in templates and keys, rubbish and id-less answers); a month of running
(bounded token cache, rate window, poll state, page budget).

## Result
Commits: see the branches; one per step.
Changed: new crates/kyubi-http-common; native-http-json-write rewritten on it (profile.rs,
run.rs, http.toml); connectors/native-openmaint/cards.toml (+ citations); architecture test
(vendor names read from profile cards; package-library pass made a fixpoint).
Tests: kyubi-http-common http (24) and tls (2); native-http-json-write core (4), cards (7),
loopback (5, unchanged); kyubi-gateway business_write; native-http-json; architecture (60).
Load: 400 concurrent requests under max_in_flight 4; 1000-page walks; 60 concurrent upserts.
Failure: refused (retried, bounded), 5xx not retried, silent = timeout once, broken TLS not
retried, expired token renewed once then 401, link broken after cards = uncertain.
Hostile: oversized body/headers/token, malformed or off-origin Link, cross-host redirect,
CRLF/dot/slash values, JSON-filter injection keys, rubbish and id-less answers.
Not run here: tools/affected.py (reviewer), real openMAINT, smoke run.
Gaps: the reader (native-http-json) keeps its own ingest transport; poll not scheduled by a
package yet.
