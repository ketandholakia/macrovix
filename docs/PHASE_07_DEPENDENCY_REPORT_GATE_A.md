# Gate A dependency report — package archives and signatures

Status: **APPROVED 2027-01-02** (Gate A) as recommended. `zip` and `flate2` were added with `T7-02`; the signature crates with `T7-03`, which also compiled `curve25519-dalek-derive` and added `fiat-crypto` to the lockfile without compiling it for Windows; neither was named here. Data from the crates.io index and API, OSV and Microsoft Learn on 2027-01-02.

## Need

`T7-02` reads and writes `.mvxpkg` ZIP archives that may be hostile. `T7-03` signs and verifies the bytes set in [ADR-064](adr/ADR-064.md). Publishers hold their own keys; the operator trusts each public key. Windows only, no network.

## ZIP

| | `zip` 9.10.1 | `rawzip` 0.5.3 | Own reader |
| --- | --- | --- | --- |
| License | MIT | MIT | — |
| New to the Windows build | 6 crates | 1 crate | 0 |
| What it does | Reads, writes, decompresses, extracts | Parses and writes the container only | — |
| Advisories in OSV for these versions | none | none | — |
| Notes | Widely used; 32 releases in the last 90 days | No dependencies; before 1.0; about 1/150 of `zip`'s recent downloads | We maintain parsing of untrusted input |

Decompression in all three cases can use `flate2` with its Rust backend, which the build already compiles.

## Signatures

| | `ed25519-dalek` 3.0.0 | `ring` 0.17.14 | ECDSA P-256, Windows CNG | `p256` 0.14.0 |
| --- | --- | --- | --- | --- |
| Algorithm | Ed25519 | Ed25519 | ECDSA P-256 | ECDSA P-256 |
| License | BSD-3-Clause | Apache-2.0 and ISC | — | Apache-2.0 or MIT |
| New to the Windows build | 6 crates | 6 crates | 0 | 18 crates |
| Notes | Rust | Rust with C and assembly; no release since March 2025 | `unsafe` calls through `windows-sys`, already a dependency | Largest graph |

Microsoft's list of CNG algorithms has no Ed25519. No advisories in OSV for the versions listed.

## Recommendation

1. **ZIP: `zip` `=9.10.1`**, `default-features = false`, `features = ["deflate-flate2"]`, with `flate2` `=1.1.11` `features = ["rust_backend"]`. This is maintained, widely used code for the part most exposed to hostile input. Adds `zip`, `typed-path`, `constant_time_eq`, `zeroize`, `zeroize_derive` and `rustversion` (MIT, Apache-2.0 or CC0 choices).
2. **Signatures: `ed25519-dalek` `=3.0.0`**, default features, verifying with `verify_strict`. It matches the plan, needs no `unsafe` code of ours, and gives one fixed signature format. Adds `ed25519-dalek`, `curve25519-dalek`, `ed25519`, `signature`, `subtle` and `zeroize`, which `zip` also uses.
3. **Random bytes for new keys: `getrandom` `=0.4.3`**, already compiled, used directly.

Together: 10 crates new to the Windows build. Hashing needs no new crate.

Choose differently if:

- **Fewest crates matters most:** `rawzip` with CNG adds 1 crate. The cost is more parsing rules of our own and `unsafe` signing code.
- **Private keys must not be exportable:** CNG can keep them in a Windows key store. With `ed25519-dalek` the publisher's key is a file that must be protected.

## Rules for `T7-02` whichever is chosen

- Never call a library's whole-archive extract. Read entry by entry and check each name with the `crates/package` rules.
- Refuse encrypted entries, links, and any method other than stored or deflate.
- Enforce entry count, size, total and ratio limits on the bytes actually produced, not on the sizes the archive declares.
- Refuse an archive whose central directory and local headers disagree, or that lists a name twice.

## Not checked

No crate was downloaded, compiled or source-reviewed. "New to the Windows build" is an estimate from registry metadata and the current `cargo tree`; adding the crates will settle it, and may move locked versions, which should be reviewed then.

## Approving this

Gate A approves these dependencies for `T7-02` and `T7-03`. It does not approve the migration (Gate B), new commands (Gate C) or installer tooling (Gate D).
