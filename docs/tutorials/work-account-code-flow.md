# A sign-in return belongs to one browser

A work-account sign-in is like collecting a parcel: the provider gives a one-use
collection code, while Kyubi keeps a separate receipt for the browser that started
it. Possessing somebody else's return URL is not enough.

The coordinator sends `response_type=code`, a random state and nonce, and an S256
PKCE challenge. The secret verifier and browser binding do not enter that URL.
Only the locally reviewed callback URI is sent. Returning state, browser binding,
provider and lifetime are checked before one token exchange. An invalid, cancelled
or timed-out admitted attempt cannot be replayed. Busy admission preserves attempts;
a full table refuses new work rather than evicting an existing browser.

On the build host, try the complete simulated code-flow walk:

```sh
cargo test --locked -p kyubi-front-door oidc::flow::tests -- --nocapture
```

The peer decodes the actual form body, checks the exact callback/client and PKCE
proof, and signs a real ID token using the existing disposable RSA fixture. Expect
all code-flow tests to pass with zero failures. Wrong browser/state/provider,
hostile/oversized codes, an expired attempt, malformed/oversized/late token answers,
a hung peer and cancellation are refusal cases. A one-use code is never retried.
No live identity provider, account, production key or plant is used. Run Rust
qualification on the configured build host; affected and platform checks run
through the mini coordination queue, without a laptop cold build.

The same verifier accepts harmless, non-critical header metadata and refuses
processing or token-supplied key extensions. Its signed header controls also run
in this branch: see [checking a work account](work-account-verification.md).
Ignoring metadata cannot bypass the signature, local role map or one-use browser
attempt. Real identity-provider compatibility still requires the later transport
and browser integration.

Endpoint and scope data are in `config/identity-flow.toml`; its shipped provider
list is empty. All endpoints and the registered callback must be canonical HTTPS
URLs without credentials, queries or fragments. Limits come from that policy and
the verification policy; neither code nor provider response supplies a fallback.
The injected token transport must use certificate verification, enforce response
budgets while reading, and refuse redirects/proxies/retries.

This slice returns only a verified local person and role, not an API credential.
It does not yet open a sign-in route or change the existing sign-in screen. The
network/discovery adapter, secure cookie handling at the actual HTTP boundary,
authentication audit admission, local sessions and revocation remain the next
integration work. Raw provider tokens never belong in URLs or browser storage.
