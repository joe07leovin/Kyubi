# Checking a work account before giving it a session

A signed work-account token is like a visitor's badge. Kyubi checks who issued it,
which site application it is for, when it expires, and whether it belongs to this
one sign-in attempt. The local access list still decides what the visitor can do.
An email address or a provider's group named “admin” grants nothing by itself.

This first piece is the verification boundary, not a browser login. Existing local
sign-in is unchanged. No ID token is accepted as an API bearer credential. The code-flow coordinator exchanges an authorization code and binds its callback to
one browser. Trusted network transport, local session issuance and the screen handoff
must still be composed before the sign-in screen can use it.

On the build host, run the signed-token simulator checks from this checkout:

```sh
cargo test --locked -p kyubi-front-door oidc::tests -- --nocapture
```

The fixtures reuse the repository's disposable RSA key, sign real compact tokens,
and inject UTC and monotonic time. No real account, identity provider, production
key, database or plant connection is used. Expect the issuer/subject mapping,
hostile token, replay, clock, capacity and public-key tests to pass. The concurrent
case prints `OIDC signed load: 512 accepted` and elapsed time; it is not a latency
qualification. The test result must have zero failures. Run Rust qualification
on the configured build host; the full affected and platform checks run on the mini
through the coordination queue. No laptop cold build is needed for these fixtures.

The owned policy is `config/identity.toml`. Its shipped provider list is empty.
Composition supplies each reviewed HTTPS issuer, client ID, subject-to-person/role
bindings and public JWKS bytes. RS256 is the first supported algorithm; another
algorithm is refused, never negotiated from a token. There are no provider-specific
branches. Fresh keys, byte/depth/count/concurrency limits and time tolerance are
captured settings. No remote key URL inside a token is fetched.

Opaque, non-critical token-header metadata such as a certificate thumbprint is
ignored; it cannot select a key, change claims or grant a role. Headers requesting
critical/unencoded processing (`crit`, `b64`) or supplying key material/locations
(`jku`, `jwk`, `x5u`, `x5c`) are refused even when null. Known security fields still
reject duplicates, and byte/depth limits apply to ignored metadata too. The signed
fixtures include synthetic Entra-, Google- and Okta-shaped headers, one accepting
and one refusing case per shape. These are local compatibility controls, not proof
of a live provider login; the extra private metadata is invented test data.

A wrong issuer/audience/nonce, bad signature, expired token, unknown person or reused
attempt returns a fixed refusal without copying the token into the error. At capacity,
new attempts are refused; existing attempts are not evicted. Keys that have passed
the configured freshness deadline refuse sign-in until a trusted refresh. This slice
has no network calls to hang; discovery, refresh, browser handoff, session revocation
and the sealed audit integration remain the next slices. Command approval stays
separate from sign-in.

Protocol references: [OpenID token validation](https://openid.net/specs/openid-connect-core-1_0.html#IDTokenValidation),
[JWT security guidance](https://www.rfc-editor.org/rfc/rfc8725.html).

Header references: [JWS processing](https://www.rfc-editor.org/rfc/rfc7515#section-4),
[Entra header fields](https://learn.microsoft.com/en-us/entra/identity-platform/id-token-claims-reference#header-claims),
[Google token examples](https://docs.cloud.google.com/docs/authentication/token-types),
[Okta token example](https://developer.okta.com/blog/2017/08/01/oidc-primer-part-3).
