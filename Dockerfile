FROM rust:1-bookworm AS build
WORKDIR /src
COPY rust-toolchain.toml ./
RUN rustup show

# Match CI on x86-64 and support arm64 workers with the same tool versions.
RUN case "$(uname -m)" in \
      x86_64) esbuild=linux-x64; \
        esbuild_sha=4ac0a36a8573ef6b612263661e7c77343a38789485344e1875cf33a498292310; \
        binaryen_sha=195ddc94f9bc89f45abdabb0b9eea86023d727ba90eac8b35b80f2544fc30572 ;; \
      aarch64) esbuild=linux-arm64; \
        esbuild_sha=c9e85311c05560f3659902c605434a890c47bc2b18a740ef21661e4968543824; \
        binaryen_sha=c58562417836c5d0493d89bdefc434933bdc097db641b483df86bcfa557a107f ;; \
      *) echo "Unsupported build architecture" >&2; exit 1 ;; \
    esac \
 && curl -fsSL --retry 3 "https://github.com/WebAssembly/binaryen/releases/download/version_132/binaryen-version_132-$(uname -m)-linux.tar.gz" -o /tmp/binaryen.tgz \
 && curl -fsSL --retry 3 "https://registry.npmjs.org/@esbuild/${esbuild}/-/${esbuild}-0.27.2.tgz" -o /tmp/esbuild.tgz \
 && echo "$binaryen_sha  /tmp/binaryen.tgz" | sha256sum --check --strict \
 && echo "$esbuild_sha  /tmp/esbuild.tgz" | sha256sum --check --strict \
 && tar -xzf /tmp/binaryen.tgz -C /opt \
 && tar -xzf /tmp/esbuild.tgz -C /opt \
 && rm /tmp/binaryen.tgz /tmp/esbuild.tgz
ENV PATH="/opt/binaryen-version_132/bin:/opt/package/bin:${PATH}" CARGO_PROFILE_DEV_DEBUG=0

COPY . .
# xtask installs the CLI at the workspace's exact published LeptosKit version.
RUN cargo xtask assets \
 && cargo xtask lk -- build --platform web --release \
 && test -s dist/pkg/plumb_app.js \
 && test -s dist/pkg/plumb_app_bg.wasm \
 && test -s dist/assets/generated/globe/instant/day.jpg \
 && test -s dist/assets/generated/globe/standard/day.jpg \
 && test -s dist/assets/generated/globe/stars.bin

FROM debian:bookworm-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl \
 && rm -rf /var/lib/apt/lists/* \
 && install -d -o 65532 -g 65532 /data
WORKDIR /app
COPY --from=build /src/target/release/plumb-server /app/plumb-server
COPY --from=build /src/dist /app/dist
ENV PORT=3000 LEPTOSKIT_SITE_ROOT=/app/dist \
    DATABASE_URL=sqlite:///data/app.db PLUMB_ATLAS_CACHE=/tmp/plumb-atlas
USER 65532:65532
EXPOSE 3000
HEALTHCHECK --interval=10s --timeout=3s --start-period=30s \
  CMD curl -fsS -o /dev/null "http://127.0.0.1:${PORT}/healthz"
ENTRYPOINT ["/app/plumb-server"]
