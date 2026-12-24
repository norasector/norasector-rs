---
name: dev
description: Start, inspect or stop the local NoraSector Rust scanner and its optional receiver or Vite frontend.
---

Run from the repository root. Read README.md for receiver options.

- For the home scanner run ./setup and verify /healthz at the printed address. Reruns reuse local/home.env and local/setup.json. Leave those files private.
- For frontend work run make web after starting the scanner. Verify that Vite proxies to the local API. Use VITE_API_URL='' when a development environment file points elsewhere.
- For native Rust work use the Compose development override and commands in docs/development.md.
- To stop the home stack run ./setup --stop. Stop only native processes launched for the current task.
- Start a hardware receiver only when requested. The same SDR cannot be opened by two receivers.
