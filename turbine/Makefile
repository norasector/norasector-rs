.PHONY: build test
build:
	cargo build --locked --release
test:
	cargo fmt --check
	cargo clippy --locked --all-targets -- -D warnings
	cargo test --locked
