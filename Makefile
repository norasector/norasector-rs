.PHONY: build test dev stop web web-build receiver check

build:
	cargo build --locked --manifest-path backend/Cargo.toml

check:
	cargo fmt --manifest-path backend/Cargo.toml --check
	cargo clippy --locked --manifest-path backend/Cargo.toml --all-targets -- -D warnings
	cargo run --locked --manifest-path backend/Cargo.toml -- check

test: check
	cargo test --locked --manifest-path backend/Cargo.toml
	python3 -m unittest discover -s tests

dev:
	./setup

stop:
	./setup --stop

receiver:
	$(MAKE) -C turbine build

web:
	cd web && npm run dev

web-build:
	cd web && npm run build
