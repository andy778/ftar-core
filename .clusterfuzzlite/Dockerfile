# OSS-Fuzz Rust builder (nightly + cargo-fuzz), pinned by digest.
FROM gcr.io/oss-fuzz-base/base-builder-rust@sha256:3428d0a90b1e7efbe2ba947bd1d0c9a70594986b4b6553804547f1fb24cfc92f
# The image's nightly (nightly-2025-09-05, Rust 1.91) is older than the crates' `rust-version`,
# and cargo will not build a crate for an older compiler. Use a newer nightly; rustc brings its
# own LLVM for the sanitizer and coverage passes. Bump it when `rust-version` passes it.
ENV RUSTUP_TOOLCHAIN=nightly-2026-11-01
RUN rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal --component rust-src
COPY . $SRC/ftar-core
WORKDIR $SRC/ftar-core
COPY .clusterfuzzlite/build.sh $SRC/
