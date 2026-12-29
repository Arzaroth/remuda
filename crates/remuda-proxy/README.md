# remuda-proxy

A Rust library for embedding a blocking HTTP proxy that accepts Chat
Completions, Responses, Messages and Gemini GenerateContent requests. It forwards compatible requests,
translates between formats, and relays streaming answers. The host chooses
the providers and controls client access. Gemini is a client protocol.
The host continues to advertise its upstream formats through `Format`.

## Build and test

From the repository root, run `cargo test --locked -p remuda-proxy`.
The library builds independently of the Remuda binary, web page and store.
To use the crate from a tagged release, add the following dependency.

```toml
[dependencies]
remuda-proxy = { git = "https://github.com/Arzaroth/remuda", tag = "v0.46.0" }
```

The optional `claude` feature exposes the Claude Code inference adapter.
Remuda opts in. Standard Messages translation works with the feature off.

## Embed a listener

1. Implement [Provider](src/provider.rs) for each upstream. Its `Login` type
   belongs to your application and can be an opaque handle. Choose the supported
   formats in preference order and supply the endpoint and headers for a request.
2. Implement [Backend](src/lib.rs) for a shared host. Authenticate each key
   and return a non-secret identifier for logging. A missing or rejected key
   gets HTTP 401 before the proxy reads the request body. Use the optional
   callbacks to attribute requests and record usage. `Backend::record`
   covers inference requests that reach a supported provider, including
   login refusals. It skips token counts, model listings and earlier rejections.
   To tie the attempts of one client request together, implement
   `Backend::attempted` instead: it receives the same record with a number the
   attempts share, whether another target was picked after this one, and how
   long it took on its own. The [attempt tests](tests/attempts.rs) show it.
   No release up to v0.51.1 has this callback, nor does the revision named
   below: depend on a later tag, or on a revision of `master` that has it.
   Return `Some(tls::Files { certificate, key })` from `Backend::tls` to
   require HTTPS for non-loopback clients. Each handshake reads the PEM
   files again. The default implementation serves HTTP. The tagged version
   in the example above predates this callback.
3. Keep the host in an `Arc`. Pass `Arc::downgrade(&host)` and
   `Some(Bind { port: 0, lan: false })` to `Control::apply`. Read the assigned
   address from `Control::status`. Keep the host alive while serving. If its
   last `Arc` is dropped, the controller reports a backend error.
   Use `provider/model` for custom providers.
4. Call `apply` with `None` or drop the controller to release the port.
   In-flight requests can finish. The listener serves plain HTTP. Keep
   `lan` false unless the network is trusted.

The [independent host test](tests/host.rs) shows the complete setup using a
mock endpoint and a synthetic login. Remuda's own [adapter](../../src/proxy/mod.rs)
connects these interfaces to the application's existing providers.

## Scoped access in the workspace

Existing hosts can continue implementing `Backend::authenticate` to return
a key ID. To restrict a client to an alias, implement `Backend::authorize`
and return an `Access` with that alias. The listener then calls
`Backend::select` before each upstream attempt. The default refuses
scoped requests, even if a live login is available.

Recheck the client's permission on every selection. Return a `Selection`
with the provider, actual model, login, journal identity and a feedback
callback. Release any store lock before returning. A 429 or 503 before
output can trigger another selection, up to 16 different targets per
request. The host sees the earlier targets in `RouteRequest::attempted`.
The [host tests](tests/host.rs) exercise both interfaces, including
revocation between attempts. To use these APIs with the Git
dependency above, replace the `tag` field with
`rev = "995d508f384a5d0d796978469616089380fa3914"`.
