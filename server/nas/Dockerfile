# The account service for a NAS (ADR-080): one static binary in an image
# without a shell or package manager, run as an ordinary user. Built by
# server/nas/build.sh, context: the repository's root. Both images are
# pinned by digest.
FROM rust:1-alpine@sha256:1906bb6dd3d6de828a5b0707f06fb35c1f1de4e79c3bceb0193df54e7caa6d32 AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY package.json ./
COPY src-tauri/update-key.pub src-tauri/
COPY server server
WORKDIR /src/server
RUN cargo build --release --locked && install -d /out/data && install -m 755 target/release/sotyware-server /out/

# Only the binary, for the update package (build.sh).
FROM scratch AS package
COPY --from=build /out/sotyware-server /

FROM gcr.io/distroless/static-debian12:nonroot@sha256:afa5c872c891853ca7fcf1f12c3edb23f7eeef36189728842dd51042ff57f7ab
COPY --from=build /out/sotyware-server /sotyware-server
# The volume takes over this folder's owner, so the service can write.
COPY --from=build --chown=65532:65532 --chmod=700 /out/data /data
ENV SOTYWARE_SERVER_ADDR=0.0.0.0:8788 \
    SOTYWARE_SERVER_DB=/data/server.sqlite3 \
    SOTYWARE_SERVER_TLS_DIR=/data/tls \
    SOTYWARE_SERVER_RELEASES_DIR=/data/releases \
    SOTYWARE_SERVER_BACKUP_DIR=/data/backups
EXPOSE 8788
VOLUME /data
HEALTHCHECK --interval=60s --timeout=10s --start-period=60s CMD ["/sotyware-server", "health"]
ENTRYPOINT ["/sotyware-server"]
CMD ["supervise"]
