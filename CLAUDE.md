# snek-studio

- HARD RULE: This repository is public to read but proprietary, all rights reserved; `LICENSE`, `NOTICE` and `AGENTS.md` apply to every agent and MUST be followed.
- Every source file MUST start with the header: `Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.`
- The app About window MUST show the same notice.
- Releases MUST come only from release-please on `main` (tags + CHANGELOG); release assets and published binaries are forbidden.
- `main` is the only long-lived branch; commits MUST follow Conventional Commits.
- The app MUST NOT train models itself; it drives the `snek-tune` CLI and reads its JSON-lines events (contract: `phineup/snek-research` `plans/snek-tune.md`).
- Secrets MUST live in the OS keychain, never in files or SQLite.
- Tests MUST pass before a commit (`npm test`, `npm run typecheck`, `cargo test` in `src-tauri`); the package manager is npm.
- The UI MUST be built with UI SDK (`@ui-sdk/react`, pinned) through the shadcn/ui components in `src/components/ui`; native controls, browser dialogs and other UI libraries are forbidden (`src/ui-rules.test.ts` checks it).
