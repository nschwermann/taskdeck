# syntax=docker/dockerfile:1
#
# taskdeck-server as a single static binary on an empty base image.
# No OS, no shell, no libc at runtime: the image is the binary.

FROM rust:1.100-alpine AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p taskdeck-server \
 && cp target/release/taskdeck-server /taskdeck-server

FROM scratch
COPY --from=build /taskdeck-server /taskdeck-server
# Mount a volume at /data so the database outlives deploys.
ENV TASKDECK_DB=/data/taskdeck.db
EXPOSE 8080
ENTRYPOINT ["/taskdeck-server"]
CMD ["serve"]
