.PHONY: all release test fmt clean desktop server browser rootfs blood
all: release
release:
	cargo build --workspace --release
test:
	cargo test --workspace --all-targets
fmt:
	cargo fmt --all
desktop:
	cargo run -p alphex-desktop
server:
	cargo run -p alphex-server -- --serve 127.0.0.1:7100
browser:
	cargo run -p blood-browser
blood:
	cargo run -p blood-cli -- --version
rootfs:
	sudo bash scripts/build-alphex-rootfs.sh
clean:
	cargo clean
