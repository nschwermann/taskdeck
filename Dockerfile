# syntax=docker/dockerfile:1
#
# taskdeck-server as a single static binary on a minimal base image.
# The runtime is busybox (static, about 1 MB) rather than an empty image so
# that hosts whose remote shell needs `sh`, such as `railway ssh`, can run
# admin commands: `taskdeck-server token create …`, `backup restore`.
#
# No BuildKit cache mounts: some hosts (Railway among them) require their own
# mount ids, and the build is small enough to run from scratch.

FROM rust:1.100-alpine AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p taskdeck-server \
 && cp target/release/taskdeck-server /taskdeck-server

FROM busybox:1.37-musl
COPY --from=build /taskdeck-server /taskdeck-server
# Mount a volume at /data so the database outlives deploys.
RUN mkdir /data && chown 65532:65532 /data
ENV TASKDECK_DB=/data/taskdeck.db
EXPOSE 8080
# Run unprivileged. Hosts that mount volumes owned by root need to run the
# container as root instead (on Railway, set RAILWAY_RUN_UID=0).
USER 65532:65532
ENTRYPOINT ["/taskdeck-server"]
CMD ["serve"]
