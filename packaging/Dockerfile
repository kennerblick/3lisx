# Build from the root of the repository:
#   docker build --file packaging/Dockerfile --tag 3lisx .

FROM rust:1.100.1-slim-trixie@sha256:391b75c3f92c9be38199a8c5b93a4e05394f1b33e288aac99f327706f918a578 AS build
# The toolchain of the image, without the development tools in rust-toolchain.toml.
ENV RUSTUP_TOOLCHAIN=1.100.1
WORKDIR /source
COPY Cargo.toml Cargo.lock ./
COPY crates crates
RUN cargo build --release --locked --package elisx
RUN mkdir --mode 700 /state

# Only the C library and certificate authorities: no shell, no package manager.
FROM gcr.io/distroless/cc-debian13:nonroot@sha256:147226966a55b5d45e282d5c504872f2b0abcc2ef2a3a7eba44f8e175f872bdd
COPY --from=build /source/target/release/3lisx /usr/local/bin/3lisx
COPY --from=build --chown=65532:65532 /state /var/lib/3lisx
USER 65532:65532
VOLUME /var/lib/3lisx
EXPOSE 80 443
ENTRYPOINT ["/usr/local/bin/3lisx"]
CMD ["run", "/etc/3lisx/config.toml"]
