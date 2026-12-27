# snek-studio

- HARD RULE: This repository is public to read but proprietary, all rights reserved; `LICENSE`, `NOTICE` and `AGENTS.md` apply to every agent and MUST be followed.
- Every source file MUST start with the header: `Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.`
- The app About window MUST show the same notice.
- No GitHub Releases or published binaries.
- The app MUST NOT train models itself; it drives the `snek-tune` CLI and reads its JSON-lines events (contract: `phineup/snek-research` `plans/snek-tune.md`).
- Secrets MUST live in the OS keychain, never in files or SQLite.
- Tests MUST pass before a commit (`npm test`, `npm run typecheck`, `cargo test` in `src-tauri`); the package manager is npm.
