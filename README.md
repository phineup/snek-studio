# snek-studio

> **Proprietary — NOT open source. Copyright (c) 2026 Phineup. All rights reserved.**
> This source is visible for reference only. Using, running, building, copying, forking, modifying,
> redistributing or serving it, and using it to train or prompt any model, is prohibited without
> prior written permission from Phineup. See [LICENSE](LICENSE), [NOTICE](NOTICE) and
> [AGENTS.md](AGENTS.md).

Desktop app (Tauri 2, Rust + React/TypeScript) that builds, launches, watches and compares
fine-tuning jobs on this machine and on remote GPUs (SSH, Modal, RunPod).

## Development (Phineup only)

- `npm install`
- `npm run tauri:dev:fake` runs the app against `fixtures/fake-snek-tune`, which replays
  `fixtures/events/*.jsonl`. `npm run tauri:dev` uses `snek-tune` from `PATH`, or the program set in
  Settings.
- UI: UI SDK behind the shadcn/ui components in `src/components/ui` (Tailwind CSS); shared
  compositions are in `src/components/common.tsx`. Add a component with `npx shadcn add <name>`.
- Tests: `npm test`, `npm run typecheck`, `cd src-tauri && cargo test`. With
  `SNEK_TUNE_REAL=<path to snek-tune>` the Rust tests also run the real `validate` and `plan`; with
  `SNEK_TUNE_REAL_BASE=<directory of a tiny base model, files not symlinks>` as well they train it on the CPU, reattach to the run after
  an app restart, merge it and cancel a second run (about 20 seconds). With
  `SNEK_TUNE_REAL_PYTHON` too, a test runs the SSH target through a fake `ssh` on this machine.
- Training runs are detached from the app. Their output is in `<app data>/runs/`, and the app finds
  them again through `snek-tune status` and `snek-tune logs --follow` (`src-tauri/src/sessions.rs`).
- The job and event schemas in `src/schema/` are copies of `snek-tune/schemas/`; refresh them by
  copying.
