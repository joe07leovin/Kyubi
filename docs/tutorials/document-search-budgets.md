# Search documents without copying the whole shelf

A search is like choosing a few pages from a library. Kyubi scores the indexed passages,
keeps only the requested best candidates as borrowed references, then copies the winners.
Equal scores keep document/page order. The index's existing passage and vector-dimension
settings bound the scan; the requested result count bounds retained candidates.

## Try the disposable walk on the build machine

```text
cargo test --locked -p kyubi-documents --lib bounded_search -- --nocapture
cargo test --locked -p kyubi-role-screen --lib document_search_tests
```

The first command compares the result with the previous full-sort ordering, including ties,
empty indexes and excessive result counts. It prints index size, retained candidates and
elapsed time for several sizes. Retained references stay at the requested count as the
index grows. The second command goes through the normal engine Look port using temporary
site settings and actual blocking workers. Expect both admission/cancellation cases to pass.
Submit wider affected/platform checks through the mini queue, never by starting SSH tests.

## Site policy

In the site's `documents.toml` beside its channel configuration, choose `searches` (concurrent
passage searches) and `search_bytes` (maximum UTF-8 bytes in a question). Shipped defaults
are in `config/documents.toml`; older site files inherit those declared defaults. Restart
the document service to capture changes. Zero or malformed settings refuse startup.

A full search budget returns `TryLater` before queuing CPU work. A question exceeding its
byte budget returns `Budget`; it is never embedded. A result limit exceeding the caller's
existing read budget also refuses before queuing. Listing documents without a search does
not consume a search slot. Cancelling a request keeps its slot reserved until the queued or
running worker actually finishes, then later queries can proceed.

Search is still a linear vector scan, not a new vector database or a promise of a fixed
latency at every index size. This changes query allocation and admission only: existing
source pages, scores, document evidence, approvals and stored WAL bytes are unchanged.
