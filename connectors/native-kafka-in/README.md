# Kafka consume in

Reads the records existing Kafka (or Redpanda) topics keep. One channel is one topic, all
of its partitions. By default each reading is one JSON object per record with its topic,
partition, offset, own time, key, value and headers (bytes in base64); setting `payload`
to `value` keeps only the exact value bytes instead.

**May repeat after a crash, never skips.** Kyubi never joins a consumer group and never
commits an offset. The read position of every topic partition (the next offset after the
records handed to Kyubi) is stored in the package data directory only when Kyubi asks for
the next read; after a restart reading continues from it, so records after it may be read
again. A repeat is the same record (same topic, partition, offset and bytes). Without a
stored position the `start` setting decides: `earliest` (default) or `latest`. Records
deleted by retention or compaction before they were read are recorded as overflow gaps.

Plaintext only (no TLS, no SASL). Compressed record batches cannot be decoded yet and are
recorded as encode-failure gaps.
