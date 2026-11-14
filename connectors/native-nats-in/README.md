# NATS JetStream consume in

Reads the messages an existing JetStream stream keeps. One channel is one exact subject;
the message data is kept byte for byte with the stream's stored time.

**May repeat after a crash, never skips.** Each session reads through its own ephemeral
pull consumer with `ack_policy: none`, so nothing is ever acknowledged to the server. The
read position (the last stream sequence handed to Kyubi) is stored in the package data
directory only when Kyubi sends the matching sealed-through receipt; after a restart reading continues from
it, so messages after it may be read again. A repeat is the same stream message (same
subject, stream sequence, bytes and stored time). Messages removed by the stream's limits
before they were read are recorded as overflow gaps.

On a leaf node, the optional JetStream domain setting reads a stream that lives on the
hub (`$JS.<domain>.API.`); each domain keeps its own read position. Empty means the
connected server's own JetStream, as before.

The consumer's replicas and storage kind (`consumer_replicas`, default 1;
`consumer_storage`, default memory) and the connection's client name (`client_name`,
default `kyubi-consume-in`) are setup data.

Plaintext NATS only (no TLS); NATS server 2.10.0 or later. Stored message headers are not kept.
