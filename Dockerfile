# The whole build and check environment: a workstation needs only Docker (TC-9). Every input is
# pinned (TC-3). The tree is mounted, never copied in.
FROM rust:1.99.1@sha256:931c2c0531a8b143e044f0f3914dfe802f15bb3d1955f0b657e9359327ac2ffc AS tools

# The second is for releases, which have the C library in them: tools/release.
RUN rustup component add clippy rustfmt && rustup target add x86_64-unknown-linux-musl

# ShellCheck v0.11.0 (SH-14).
COPY --from=koalaman/shellcheck@sha256:61862eba1fcf09a484ebcc6feea46f1782532571a34ed51fedf90dd25f925a8d \
     /bin/shellcheck /usr/local/bin/shellcheck

# The published binaries: minutes faster than building them.
ARG DENY=0.20.2 DENY_SHA256=9f12ed4c49936e09b48bf862b595cde2fe64fcbd9d74dfacac6131ca824c8d5f
ARG NEXTEST=0.9.146 NEXTEST_SHA256=682c21b777c333e96fd532e114d3a5a894e0729ab88d94c0a9f20f8419695428
RUN cd /tmp \
 && curl -fsSL -o deny.tgz "https://github.com/EmbarkStudios/cargo-deny/releases/download/$DENY/cargo-deny-$DENY-x86_64-unknown-linux-musl.tar.gz" \
 && curl -fsSL -o nextest.tgz "https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-$NEXTEST/cargo-nextest-$NEXTEST-x86_64-unknown-linux-gnu.tar.gz" \
 && printf '%s\n' "$DENY_SHA256  deny.tgz" "$NEXTEST_SHA256  nextest.tgz" | sha256sum -c - \
 && tar xzf deny.tgz --strip-components=1 -C /usr/local/bin "cargo-deny-$DENY-x86_64-unknown-linux-musl/cargo-deny" \
 && tar xzf nextest.tgz -C /usr/local/bin cargo-nextest \
 && rm deny.tgz nextest.tgz

# strace, which makes system calls fail in tests (TS-25). From its source, as Debian's changes with its point releases. The sum is
# of what was downloaded on 2027-01-01.
ARG STRACE=6.17 STRACE_SHA256=0a7c7bedc7efc076f3242a0310af2ae63c292a36dd4236f079e88a93e98cb9c0
RUN cd /tmp \
 && curl -fsSL -o strace.tar.xz "https://github.com/strace/strace/releases/download/v$STRACE/strace-$STRACE.tar.xz" \
 && printf '%s\n' "$STRACE_SHA256  strace.tar.xz" | sha256sum -c - \
 && tar xJf strace.tar.xz && cd "strace-$STRACE" \
 && ./configure -q --enable-mpers=no --disable-dependency-tracking && make -s -j4 > /dev/null \
 && install -s src/strace /usr/local/bin/ && cd /tmp && rm -r "strace-$STRACE" strace.tar.xz

# The standard's own tools. Read each before adopting it, and each change before moving the commit:
# the gate wants the review in docs/tool-reviews.md (AD-7). In a target directory kept from another
# commit, cargo installs the old binary under the new hash, so none is taken from the environment.
ARG PARANOID_TOOLS_REV=a728383f56cc88fcdf2ea8ecab0b9dab1fb5ba5f
RUN env -u CARGO_TARGET_DIR cargo install --locked --root /usr/local \
      --git https://github.com/odclcslkrpb5k/paranoid-typescript --rev "$PARANOID_TOOLS_REV" \
      panic-sites prove-checks rust-checks

# The container runs as the workstation's user, who owns none of the image. What cargo downloads
# goes in the tree, under .cache.
ENV HOME=/tmp CARGO_HOME=/work/.cache/cargo
WORKDIR /work
CMD ["./check"]

# Fuzzing: a nightly compiler, as libFuzzer needs its -Z flags. On top of the other image, which does without.
FROM tools AS fuzz
ARG FUZZ_NIGHTLY=nightly-2026-10-15 CARGO_FUZZ=0.13.2
RUN export CARGO_HOME=/usr/local/cargo && rustup toolchain install "$FUZZ_NIGHTLY" --profile minimal \
 && env -u CARGO_TARGET_DIR cargo install --locked --root /usr/local "cargo-fuzz@$CARGO_FUZZ"
ENV FUZZ_NIGHTLY=$FUZZ_NIGHTLY
