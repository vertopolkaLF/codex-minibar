# ureq 2.12.1 local patch

Source: crates.io ureq 2.12.1, Apache-2.0 OR MIT (licenses retained).

`src/unit.rs` emits origin-form request targets inside HTTPS CONNECT tunnels.
Previously an HTTP proxy made ureq send absolute-form even after CONNECT;
Cursor's Envoy gateway rejects that form with plain HTTP 403 Forbidden.
Plain HTTP proxy requests retain absolute-form. Query encoding is unchanged.
Regression tests cover HTTPS, explicit ports, HTTP forwarding, and queries.

The pool checks its global limit and evicts an old socket under one lock.
Idle connections are keyed by destination and proxy. Checkout restores
the request timeouts, and a response with unread buffered bytes cannot
return its connection to the pool. CONNECT setup uses a non-poolable
stream. The loopback tests in tests/ureq_proxy_pooling.rs in the main
repository exercise the actual patched dependency.

The local HTTP parser also handles informational responses, connection
tokens, status validation, empty reads and incomplete chunked transfers.
Redirect errors point at the failed target. The cureq example uses normal
certificate validation and no longer advertises the unfinished -k option.

With the optional http-crate or http-interop features, use
`response.try_into_http(ureq::Response::into_string)` (http 1.x) or
`response.try_into_http_02(ureq::Response::into_string)` (http 0.2)
to propagate body errors. Existing From adapters retain their infallible
signature and can panic on incomplete or oversized responses.
