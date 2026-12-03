# Changelog

## 0.1.0 (not released yet)

The first version.

- **A client with its protections always on** (`HttpClient::builder`): HTTPS only, with the certificate checked against the list of authorities of the system; no redirect followed; no proxy of the system; no address inside a network, written in the request or pointed to by its name; errors without the address.
- **Limits** of the time of connecting (5 s) and of a request (30 s), and of the size of an answer (1 MiB), which the builder can change and not remove.
- **`post_form`** sends a form, and **`get`** a request with its fields encoded in the address; both give back every answer whatever its status (`Response`), unless the caller named the status an error with `error_statuses`.
- **Trying again** (`Retry`), when a request asks for it: only when the client could not connect or the answer is `429` or `503`, and on the statuses the request names; after pauses that double and are spread at random, and after a `Retry-After` of up to 10 seconds.
