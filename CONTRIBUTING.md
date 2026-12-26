# Contributing to NoraSector

Start with the [development guide](docs/development.md) for the signal path, toolchains and test commands. The [example catalog](config/example/) works without a radio or any service accounts.

## A useful change

- Reproduce the issue with the example catalog or a small synthetic fixture. Include the OS, browser and receiver type when relevant. Remove credentials, real calls and identifying data from logs.
- Keep local catalogs, web overrides and Fly settings in [your site](docs/site.md). Use `local/` for exports, keys, generated files and captures. Check `git diff --cached` before committing. A file that was already tracked stays tracked even after adding an ignore rule.
- Preserve interoperability across independently deployed services. For changes to audio framing, run both Rust test suites against the [shared fixture](tests/fixtures/opus-frame.bin). For changes to WebRTC, recording access or storage, also run `tools/integration`.
- Describe the impact on existing installations, how you tested the change and any settings people need to migrate. For UI changes, include a screenshot with fictional data.
- Keep the [licenses and upstream notices](NOTICES.md) with the corresponding components. Include the origin and license for new third-party code, images or datasets.

## Before releasing

Run the [test suites](docs/development.md#checks) with the locked dependencies. Then inspect every ref that would become public. With Gitleaks and cargo-audit installed, run these checks from the repository root.

```sh
git ls-files -- site local 'fly/*/fly.toml'
git log --all --format= --name-only -- site local 'fly/*/fly.toml' | sort -u
gitleaks git --log-opts=--all --redact=100
cargo audit --file backend/Cargo.lock
cargo audit --file turbine/Cargo.lock
npm --prefix web audit
```

The first command should be empty. Inspect historical paths and scan results separately. Check GitHub branches, tags, issues, pull requests, workflow logs and release assets for installation data. Rotate any exposed credentials before publishing.

Cargo can record optional database drivers in a lockfile. For a finding, inspect the dependency path with `cargo tree --locked --manifest-path backend/Cargo.toml --target all -i libsqlite3-sys`, substituting the package in question. Check the feature set of each build you distribute. The scanner uses PostgreSQL.

Finally, clone the proposed release into a fresh folder. Run `./setup --init`, `./setup --check` and `./setup` on a machine with free ports. Confirm the fictional River County catalog loads without a private checkout or operator credentials. Stop that instance with `./setup --stop`. Keep the private deployment repository separate when publishing source or building public images.
