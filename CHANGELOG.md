# Changelog

Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE. This changelog records
changes only; it grants no right to use, run or distribute the software.

## 0.1.0 (2026-12-28)

### Features

* App skeleton with the proprietary notice in every source file and in the About window.
* Local connection with hardware detection (OS, CPU, memory, disk, CUDA or MPS).
* SSH, Modal and RunPod connections: settings in SQLite, secrets in the OS keychain, health checks.
* Job builder: form and YAML editor checked against the snek-tune job schema; validate, plan and run
  through `snek-tune --json` with live logs and loss charts; run history.
