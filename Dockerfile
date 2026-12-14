# tiktokrich – Rust-Backend + Web-Seite + Claude-Code-CLI in einem Image.
# 1) Rust bauen
FROM rust:1-slim-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
# Abhängigkeiten vorab bauen (Docker-Cache), dann der echte Code
RUN mkdir src && echo 'fn main() {}' > src/main.rs && cargo build --release --locked && rm -rf src
COPY src ./src
COPY web ./web
RUN touch src/main.rs && cargo build --release --locked

# 2) Laufzeit: Node + Claude Code CLI (Chats laufen über das Claude-Abo, kein API-Key)
#    dazu alles für die Video-Skills: ffmpeg, Python, Chromium-Bibliotheken
FROM node:22-bookworm-slim
ARG CLAUDE_CODE_VERSION=latest
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates tini curl git unzip bzip2 xz-utils \
      ffmpeg python3 python3-venv python3-pip fonts-noto-color-emoji fonts-liberation \
 && npm install -g @anthropic-ai/claude-code@${CLAUDE_CODE_VERSION} \
 && npx --yes playwright@1.49.1 install-deps chromium \
 && npm cache clean --force \
 && rm -rf /var/lib/apt/lists/*

# 3) Animation-Skills (github.com/artemnovitckii/claude-animation-skills), fest auf einen Stand
ARG SKILLS_REF=e225238a715e5533c0c8f1579eb159a2b849760a
ARG SKILLS_VOICE=1
ENV SKILLS_DIR=/opt/animation-skills
RUN git clone https://github.com/artemnovitckii/claude-animation-skills.git $SKILLS_DIR \
 && git -C $SKILLS_DIR checkout $SKILLS_REF && rm -rf $SKILLS_DIR/.git $SKILLS_DIR/docs \
 && chown -R node:node $SKILLS_DIR
USER node
ENV HOME=/home/node
# Setup: three.js, Playwright-Chromium, GSAP, HyperFrames, mit SKILLS_VOICE=1 auch Stimme + Wort-Timing (~1 GB)
RUN bash $SKILLS_DIR/kit/setup.sh $([ "$SKILLS_VOICE" = 1 ] && echo --voice) \
 && rm -rf $HOME/.npm/_cacache
# Probe-Render: lädt HyperFrames' Browser schon beim Bauen und zeigt, dass alles läuft
RUN mkdir -p /tmp/probe && cd /tmp/probe \
 && echo '{"label":"Test","values":[1,2,4,8]}' > probe.json \
 && python3 $SKILLS_DIR/skills/graph/build.py probe.json \
 && test -s probe.mp4 && cd / && rm -rf /tmp/probe
USER root

COPY --from=build /src/target/release/tiktokrich /usr/local/bin/tiktokrich

# ohne Root; /data ist das Volume (Claude-Login, Sessions, Chats, Videos)
RUN mkdir -p /data && chown -R node:node /data
USER node
ENV DATA_DIR=/data PORT=8080 HOME=/home/node
VOLUME /data
EXPOSE 8080

HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
  CMD curl -fsS http://127.0.0.1:8080/api/health || exit 1

ENTRYPOINT ["tini", "--"]
CMD ["tiktokrich"]
