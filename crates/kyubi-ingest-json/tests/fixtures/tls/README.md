# Public TLS test material

These disposable certificates and the server private key are intentionally
public test fixtures. They are not Kyubi deployment credentials and must never
be used for a real service. The CA private key is not included.

The server certificate covers localhost and 127.0.0.1. The wrong-host certificate
uses the same test key/CA and covers only wrong.invalid. Tests require explicit
trust of ca.pem; the CA is never installed in the operating system.

Validity: 2026-11-05 through 2036-11-02. Renew the fixtures before expiry. A test
machine clock outside this interval should fail certificate validation.
