# F-03 dependency report — loopback HTTP client

Status: **APPROVED 2027-01-01** (Gates 3 and 4) and added. Data from crates.io, docs.rs and OSV on 2027-01-01.

## Need

POST JSON to `127.0.0.1` or `[::1]` and read a streamed reply, in a new transport crate. No TLS, no name lookup, no redirects, no proxy, with a deadline and size limits. The server is the operator's, but its replies are untrusted.

## Options

| | `ureq` 3.6.1 | `minreq` 3.0.0 | `attohttpc` 0.32.0 | `reqwest` 0.13.6 | Own code on `std` |
| --- | --- | --- | --- | --- | --- |
| License | MIT or Apache-2.0 | ISC | MPL-2.0 | MIT or Apache-2.0 | — |
| Crates in its graph, default features off | 10 | 1 | 42 | 85 (with `blocking`) | 0 |
| Names not already in `Cargo.lock` | 3 | 1 | 1 | 0 | 0 |
| Advisories in OSV | none | none | none | none | — |

"Not already in `Cargo.lock`" is not the same as new to the Windows build: the lock also lists crates built only for other platforms, and neither `reqwest` nor `httparse` is compiled for Windows today. The graph counts are from a throwaway lockfile; nothing was compiled.

## Recommendation: `ureq` `=3.6.1`, `default-features = false`

- Established and synchronous, matching the adapter trait. Turning the default features off removes TLS and gzip.
- Brings `ureq`, `ureq-proto` 0.7.3 and `utf8-zero` 0.8.1 (all MIT or Apache-2.0, all from the same GitHub account, no advisories). Its other dependencies are already locked at compatible or matching versions.
- **Two defaults must be changed**, each with a test: it reads a proxy from the environment (`proxy(None)`), and it follows up to 10 redirects (`max_redirects(0)`).

Alternatives:

- `minreq`: smallest, one crate with no dependencies, and proxy support is off unless enabled. It follows up to 100 redirects unless turned off, has a whole-seconds timeout and no default one, and 3.0 is a recent major release with far less use.
- Own code: no supply-chain change, no redirect or proxy behavior to disable, and short read timeouts would let Cancel take effect at once. The cost is maintaining HTTP and chunked-reply parsing of untrusted input.
- `attohttpc` and `reqwest`: much larger graphs for nothing this needs.

## Consequences for F-03

- A blocking read cannot be interrupted by the cancel flag. With a library, Cancel stops waiting and abandons the request thread, which ends at its deadline; the local server may keep generating until then.
- AI settings currently accept `localhost`. The plan allows only the literal addresses, so the adapter must refuse `localhost` or the setting must change.

## Approving this

Gate 3 approves the one dependency. Gate 4, connecting to a loopback endpoint, is separate and also needed for F-03.
