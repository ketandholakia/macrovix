# Phase 5 — Authoritative Python & Debugger Dependency Installation Report (NOT INSTALLED)

> **Status:** Proposal only — **no Python runtime, `debugpy`, or `netcoredbg` package has been installed**, and **Node `--inspect` remains disabled**.

## 1. Recommended Maintained Python Release (Windows x64)
- **Recommended version:** **Python 3.13.16** (final official Windows binary installer on the maintained 3.13 branch under PEP 719; `3.13.17+` security-only updates are source-only without official Windows installers).
- **Installer:** `python-3.13.16-amd64.exe`
- **Official download URL:** `https://www.python.org/ftp/python/3.13.16/python-3.13.16-amd64.exe`
- **Published SHA-256 (`python.org`):** `fb4f9f5d438b2396da0086dc70b935c530cb578e37adc6d354f7ad2037fee83b`
- **Locally calculated SHA-256:** *Not yet downloaded (must match published SHA-256 via `Get-FileHash -Algorithm SHA256` before execution).*
- **Signature / Authenticode evidence:** Official `python.org` Windows installers carry a **Python Software Foundation** Authenticode signature and companion `.sigstore` bundle (`python-3.13.16-amd64.exe.sigstore`); must be verified via `Get-AuthenticodeSignature` (`Status = Valid`) before installation.
- **License:** PSF License Agreement v2 (permissive, compatible with local tooling; redistribution requires preserving PSF copyright/notice).

## 2. Compatible `debugpy` Release & Wheel
- **Recommended version:** `debugpy==1.8.22`
- **Wheel:** `debugpy-1.8.22-cp313-cp313-win_amd64.whl`
- **Official download URL (`pypi.org`):** `https://pypi.org/project/debugpy/1.8.22/#files`
- **Published SHA-256 (`pypi.org`):** `f49b1d6cecf326b63c06d7f517e4a6642777f758c58cb799e7bc5a6dd74721c2`
- **Locally calculated SHA-256:** *Not yet downloaded (must be installed with `--require-hashes` into an isolated venv).*
- **License:** MIT License (requires preserving MIT copyright/permission notice if redistributed).

## 3. Verified `netcoredbg` Release & Archive
- **Recommended version:** `netcoredbg 3.2.0-1092` (Samsung)
- **Archive:** `netcoredbg-win64.zip`
- **Official download URL (`github.com`):** `https://github.com/Samsung/netcoredbg/releases/download/3.2.0-1092/netcoredbg-win64.zip`
- **Published / Package-Manifest SHA-256:** `3c410a45fa502415203a94fcb88654af65bf8e3dac158a5527a722e7a6b9274a`
- **Locally calculated SHA-256:** *Not yet downloaded (must verify `Get-FileHash` and archive contents `netcoredbg.exe` SHA-256 before pinning).*
- **License:** MIT License (requires preserving MIT copyright/permission notice if redistributed).

## 4. Installation & Rollback Procedure (Gated — Do Not Execute Without Approval)
1. **Install Python 3.13.16** into an isolated per-machine/per-user pinned path (`InstallAllUsers=0 Include_launcher=0 Include_test=0`), verify `Get-AuthenticodeSignature`, `Get-FileHash`, and pin `python.exe` SHA-256 in Rust (`EXPECTED_PYTHON_EXE`, `EXPECTED_PYTHON_SHA256`).
2. **Install `debugpy==1.8.22`** into a dedicated offline venv using `pip install --no-deps --require-hashes` against a pinned hash file.
3. **Extract `netcoredbg-win64.zip`** into a versioned tools directory (`tools/netcoredbg/3.2.0-1092/`) and pin `netcoredbg.exe` SHA-256 in Rust.
4. **Rollback:** Uninstall `Python 3.13.16` via `python-3.13.16-amd64.exe /uninstall /quiet`, remove the dedicated venv and `tools/netcoredbg/3.2.0-1092/` directory, and revert pinned SHA-256 constants if needed.
