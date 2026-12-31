.PHONY: build test
build:
	cargo build --locked --release
test:
	cargo fmt --check
	cargo clippy --locked --all-targets -- -D warnings
	cargo test --locked
	python3 -m unittest discover -s tools

.PHONY: m1 m1-test m1-bench
m1:
	$(MAKE) -C m1
m1-test:
	$(MAKE) -C m1 test
	cargo test --locked --release --features m1
m1-bench:
	cargo test --locked --release --features m1 --bin turbine throughput -- --ignored --nocapture

.PHONY: channelizer-test channelizer-bench
channelizer-test:
	cargo clippy --locked --all-targets --features channelizer -- -D warnings
	cargo test --locked --release --features channelizer
channelizer-bench:
	cargo test --locked --release --features channelizer --bin turbine bank_bench -- --ignored --nocapture

.PHONY: vocoder-test vocoder-bench
vocoder-test:
	cargo clippy --locked --all-targets --features m1-vocoder -- -D warnings
	cargo test --locked --release --features m1-vocoder
vocoder-bench:
	cargo test --locked --release --features channelizer --bin turbine vocoder_bench -- --ignored --nocapture
	cargo test --locked --release --features m1-vocoder --bin turbine vocoder_bench -- --ignored --nocapture
