FROM rust:1-alpine AS build
WORKDIR /src
RUN apk add --no-cache build-base
COPY server/Cargo.toml server/Cargo.toml
COPY server/src server/src
WORKDIR /src/server
RUN cargo build --release

FROM alpine:3.22 AS runtime
WORKDIR /app
RUN apk add --no-cache ca-certificates wget \
    && addgroup -S -g 1654 app \
    && adduser -S -D -H -u 1654 -G app app \
    && mkdir -p /data/downloads \
    && chown -R app:app /data
COPY --from=build /src/server/target/release/cloudroom-server /usr/local/bin/cloudroom-server
ENV PORT=8080 CLOUDROOM_DATA=/data
USER app
EXPOSE 8080
VOLUME /data
HEALTHCHECK --interval=30s --timeout=3s --start-period=10s --retries=3 CMD wget -qO- http://127.0.0.1:8080/health || exit 1
ENTRYPOINT ["/usr/local/bin/cloudroom-server"]
