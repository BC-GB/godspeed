FROM docker.io/library/node@sha256:0042e17d232a87a2cd485be1da7900fca4d10a4ad11b29e9285da1d2e54798c9 AS node

FROM node AS debian
# APT verifies the signed indexes and package hashes from these dated snapshots.
RUN --network=none rm /etc/apt/sources.list.d/debian.sources \
 && printf '%s\n' \
    'deb [check-valid-until=no] http://snapshot.debian.org/archive/debian/20261128T000000Z/ bookworm main' \
    'deb [check-valid-until=no] http://snapshot.debian.org/archive/debian/20261128T000000Z/ bookworm-updates main' \
    'deb [check-valid-until=no] http://snapshot.debian.org/archive/debian-security/20261128T000000Z/ bookworm-security main' \
    > /etc/apt/sources.list.d/godspeed.list

FROM debian AS server-build
RUN apt-get -o APT::Update::Error-Mode=any update \
 && apt-get install -y --no-install-recommends ca-certificates cmake g++ libssl-dev make pkg-config xz-utils \
 && rm -rf /var/lib/apt/lists/*
ADD --checksum=sha256:8426a3d170a5879f5682f5fbdd024a1779b3951e7baba685af2d6dc32a6dfc15 https://static.rust-lang.org/dist/2026-04-16/rustc-1.95.0-x86_64-unknown-linux-gnu.tar.xz /toolchain/rustc-1.95.0-x86_64-unknown-linux-gnu.tar.xz
ADD --checksum=sha256:e74edd2cf7d0f1f1383b4f00eb90c843750bc489e2ccf7214e6476678a907425 https://static.rust-lang.org/dist/2026-04-16/cargo-1.95.0-x86_64-unknown-linux-gnu.tar.xz /toolchain/cargo-1.95.0-x86_64-unknown-linux-gnu.tar.xz
ADD --checksum=sha256:047ea7098803d3500fa1072e9cee5392697e21525559e4458128a2bf874aa382 https://static.rust-lang.org/dist/2026-04-16/rust-std-1.95.0-x86_64-unknown-linux-gnu.tar.xz /toolchain/rust-std-1.95.0-x86_64-unknown-linux-gnu.tar.xz
RUN --network=none set -eu; cd /toolchain; \
    for archive in *.tar.xz; do \
        tar -xJf "$archive"; \
        sh "${archive%.tar.xz}/install.sh" --prefix=/usr/local --disable-ldconfig; \
        rm -rf "${archive%.tar.xz}" "$archive"; \
    done; \
    rustc --version
ENV CARGO_HOME=/cargo CARGO_REGISTRIES_CRATES_IO_PROTOCOL=sparse CARGO_BUILD_JOBS=4 \
    CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_PROFILE_RELEASE_OPT_LEVEL=1
WORKDIR /source
COPY . .
RUN cargo fetch --locked --target x86_64-unknown-linux-gnu
RUN --network=none cargo build --frozen --release --target x86_64-unknown-linux-gnu -p gs-server --bin godspeed-server \
 && install -Dm0555 /source/target/x86_64-unknown-linux-gnu/release/godspeed-server /out/godspeed-server \
 && rm -rf /source/target

FROM debian AS browser-build
RUN apt-get -o APT::Update::Error-Mode=any update \
 && apt-get install -y --no-install-recommends ca-certificates unzip \
 && rm -rf /var/lib/apt/lists/*
WORKDIR /source
COPY package.json package-lock.json ./
RUN npm ci --ignore-scripts --no-audit --no-fund
COPY . .
RUN node scripts/fetch-model.mjs && node scripts/fetch-pdfium.mjs && node scripts/fetch-onnxruntime.mjs
RUN --network=none node --input-type=module -e 'import { stageBrowserAssets } from "./scripts/stage-browser-assets.mjs"; stageBrowserAssets()'

FROM node AS study
WORKDIR /opt/godspeed
COPY --from=server-build /out/godspeed-server ./
COPY --from=browser-build /source/dist-ui/ ./ui/
COPY --from=browser-build /source/.stage/pdfjs-dist/ ./pdfjs-dist/
COPY --from=browser-build /source/models/ ./models/
COPY --from=browser-build /source/.stage/libpdfium.so /source/.stage/libonnxruntime.so ./
COPY deploy/isolated/browser/study.mjs deploy/isolated/browser/relay.mjs ./
USER node
ENTRYPOINT ["node", "/opt/godspeed/study.mjs"]

FROM node AS view
COPY deploy/isolated/prepare.mjs /setup/prepare.mjs
COPY deploy/isolated/browser/gateway.mjs deploy/isolated/browser/view.mjs /opt/gateway/
USER node
ENTRYPOINT ["node", "/opt/gateway/view.mjs"]

FROM node AS broker-source
ADD --checksum=sha256:4b88510dc1e12ddd9f54db4c44903c80d979858120c38451e984bb48ec56b4c0 https://codeload.github.com/BC-GB/learnharness/tar.gz/7198055676a37520e6fa266bcd8c0cc406c64b94 /tmp/broker.tar.gz
RUN --network=none mkdir /upstream \
 && tar -xzf /tmp/broker.tar.gz --strip-components=3 -C /upstream \
    learnharness-7198055676a37520e6fa266bcd8c0cc406c64b94/security/broker

FROM broker-source AS godspeed-broker-source
COPY deploy/isolated/provider-plan.mjs /setup/provider-plan.mjs
RUN --network=none node /setup/provider-plan.mjs

FROM node AS broker
WORKDIR /broker-code
COPY --from=godspeed-broker-source /upstream/server.mjs /upstream/subscription.mjs /upstream/subscription-transport.mjs \
    /upstream/egress.mjs /upstream/admin.mjs /upstream/view.mjs \
    /upstream/index.html /upstream/client.js /upstream/account.html /upstream/account.js /upstream/style.css ./
RUN --network=none mkdir /broker /control /state /app-ipc /view-secret /subscription /policy /egress \
 && chown node:node /broker /control /state /app-ipc /view-secret /subscription /policy /egress
COPY deploy/isolated/account.mjs deploy/isolated/admission.mjs deploy/isolated/teacher-account.mjs /setup/
USER node
CMD ["node", "server.mjs"]

FROM debian AS firewall-tools
RUN apt-get -o APT::Update::Error-Mode=any update \
 && apt-get install -y --no-install-recommends iptables \
 && rm -rf /var/lib/apt/lists/* /etc/apt/sources.list.d/godspeed.list

FROM firewall-tools AS firewall
COPY --from=broker-source --chmod=0555 /upstream/view-network.sh /usr/local/bin/view-network
ENTRYPOINT ["/usr/local/bin/view-network"]
HEALTHCHECK --interval=1s --timeout=1s --retries=3 CMD test -f /run/fw-ready && grep -q 'CapBnd:[[:space:]]*0000000000000000' /proc/1/status

FROM firewall-tools AS egress
COPY --from=broker-source --chmod=0555 /upstream/egress-network.sh /usr/local/bin/egress-network
ENTRYPOINT ["/usr/local/bin/egress-network"]
HEALTHCHECK --interval=1s --timeout=1s --retries=3 CMD test -f /run/fw-ready && grep -q 'CapBnd:[[:space:]]*0000000000000000' /proc/1/status

FROM node AS tutor-source
ADD --checksum=sha256:20f7c43bd9ac2aacbbdaafc9743ebc03280f017da980e3dab48362c0b3b04db2 https://codeload.github.com/BC-GB/learnharness/tar.gz/f3cc51460dac5e3c3cc9d37fdd9c10f703447736 /tmp/tutor.tar.gz
RUN --network=none mkdir /upstream \
 && tar -xzf /tmp/tutor.tar.gz --strip-components=1 -C /upstream \
    learnharness-f3cc51460dac5e3c3cc9d37fdd9c10f703447736/src/agent/broker-request-body.ts \
    learnharness-f3cc51460dac5e3c3cc9d37fdd9c10f703447736/src/agent/image-processing \
    learnharness-f3cc51460dac5e3c3cc9d37fdd9c10f703447736/src/agent/tools/learner-image-dimensions.ts

FROM node AS tutor
WORKDIR /app
COPY deploy/isolated/tutor/package.json deploy/isolated/tutor/package-lock.json ./
RUN npm ci --ignore-scripts --no-audit --no-fund
COPY --from=tutor-source /upstream/src/ ./src/
COPY deploy/isolated/tutor/entry.mjs deploy/isolated/tutor/worker.mjs deploy/isolated/tutor/session-peer.mjs /worker/
RUN --network=none ln -s /app/node_modules /worker/node_modules \
 && node --import tsx -e "import('./src/agent/broker-request-body.ts')" \
 && node -e "require('@silvia-odwyer/photon-node')"
USER node
