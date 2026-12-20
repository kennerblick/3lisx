# Build from the root of the repository:
#   docker build --file packaging/Dockerfile --tag 3lisx .

FROM node:26.15.0-trixie-slim@sha256:d1bc497dd8ceb2b022365a924f667bca16d1cfe64079911ede70f426a8346818 AS web
WORKDIR /web
COPY web ./
# Without scripts of packages, see .npmrc.
RUN npm ci && npm run build

FROM rust:1.100.1-slim-trixie@sha256:391b75c3f92c9be38199a8c5b93a4e05394f1b33e288aac99f327706f918a578 AS build
# The toolchain of the image, without the development tools in rust-toolchain.toml.
ENV RUSTUP_TOOLCHAIN=1.100.1
# Stores the list of crates in the executable, for the bill of materials (ADR-0033).
RUN cargo install cargo-auditable --version 0.7.8 --locked
WORKDIR /source
COPY Cargo.toml Cargo.lock ./
COPY crates crates
# Part of 3lisx-migrate (ADR-0054).
COPY packaging/3lisx.service packaging/
COPY --from=web /web/dist web/dist
RUN cargo auditable build --release --locked --package elisx --package elisx-migrate
# User 65532 runs the server, 65533 the management. The directory of the control socket
# hands down its group to the socket (setgid).
RUN mkdir --parents /empty/server /empty/admin /empty/run \
    && mkdir --mode 700 /empty/server/3lisx /empty/admin/3lisx-admin \
    && mkdir --mode 2750 /empty/run/3lisx
# The server looks up the user of the management here (ADR-0047).
RUN printf '%s:/:/sbin/nologin\n' root:x:0:0:root nobody:x:65534:65534:nobody \
    elisx:x:65532:65532:3lisx elisx-admin:x:65533:65533:3lisx-management > /empty/passwd

# Without 3lisx-migrate, which takes over web servers of the machine itself.
# Only the C library and certificate authorities: no shell, no package manager.
FROM gcr.io/distroless/cc-debian13:nonroot@sha256:147226966a55b5d45e282d5c504872f2b0abcc2ef2a3a7eba44f8e175f872bdd
COPY --from=build /source/target/release/3lisx /usr/local/bin/3lisx
COPY --from=build /empty/passwd /etc/passwd
COPY --from=build --chown=65532:65532 /empty/server /var/lib
COPY --from=build --chown=65533:65533 /empty/admin /var/lib
COPY --from=build --chown=65532:65533 /empty/run /run
USER 65532:65532
VOLUME /var/lib/3lisx /var/lib/3lisx-admin
EXPOSE 80 443
ENTRYPOINT ["/usr/local/bin/3lisx"]
CMD ["run", "/etc/3lisx/config.toml"]
