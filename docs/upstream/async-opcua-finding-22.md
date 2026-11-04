Title: Session event loop busy-spins after a publish request is refused, when a publish trigger is pending

Summary: When the server refuses additional publish requests (e.g. BadTooManyPublishRequests), the client backs off until the next publish response arrives. If trigger_publish_now() is called during this back-off, the trigger is never marked as seen, so the session loop wakes repeatedly and spins until the next response, which under high latency can be seconds away.

Impact: High CPU use and very large volumes of debug logging during back-off; under latency the spin can last for the full round-trip time.

Steps to reproduce: Connect to a server that limits outstanding publish requests (opc-plc refuses beyond roughly 20–29); add latency to its responses; call trigger_publish_now() repeatedly to keep requests in flight; observe the loop spinning while backed off.

Suggested fix: In the back-off branch, mark a pending trigger as seen (or defer it to the next response) instead of leaving it pending.

Workaround: Avoid triggering extra publishes; size the server-side monitored-item queues so values are held until requests arrive.
