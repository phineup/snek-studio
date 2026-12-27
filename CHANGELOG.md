# Changelog

Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE. This changelog records
changes only; it grants no right to use, run or distribute the software.

## [0.2.0](https://github.com/phineup/snek-studio/compare/snek-studio-v0.1.0...snek-studio-v0.2.0) (2026-12-27)


### Features

* add compare and artifacts views, push to Hugging Face and a UI SDK interface ([d272cec](https://github.com/phineup/snek-studio/commit/d272cec01b16fcec5884dc2526b44997102fe34f))
* run jobs on SSH hosts, Modal and RunPod and show unsupported targets cleanly ([d19dedf](https://github.com/phineup/snek-studio/commit/d19dedfdc875999d6b67532e94f16c7d4dac92e5))
* run real snek-tune jobs end to end with reattach, merge and fuller history ([5ace3be](https://github.com/phineup/snek-studio/commit/5ace3beec206264c86c09ae51d658bd24db5dfa7))

## 0.1.0 (2026-12-28)

### Features

* App skeleton with the proprietary notice in every source file and in the About window.
* Local connection with hardware detection (OS, CPU, memory, disk, CUDA or MPS).
* SSH, Modal and RunPod connections: settings in SQLite, secrets in the OS keychain, health checks.
* Job builder: form and YAML editor checked against the snek-tune job schema; validate, plan and run
  through `snek-tune --json` with live logs and loss charts; run history.
