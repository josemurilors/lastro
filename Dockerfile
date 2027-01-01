FROM node:24.24.0-trixie-slim AS web
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN npm ci
COPY web/ ./
RUN npm run build

FROM rust:1.101.0-slim-trixie AS rust
WORKDIR /src
# Camada de dependências: compila com fontes vazias para o cache sobreviver a mudanças no código.
COPY Cargo.toml Cargo.lock ./
COPY crates/api/Cargo.toml crates/api/
COPY crates/core/Cargo.toml crates/core/
COPY crates/vault/Cargo.toml crates/vault/
RUN mkdir -p crates/api/src crates/core/src crates/vault/src \
    && echo 'fn main() {}' > crates/api/src/main.rs \
    && touch crates/core/src/lib.rs crates/vault/src/lib.rs \
    && cargo build --release --locked
COPY crates/ crates/
COPY migrations/ migrations/
RUN touch crates/*/src/*.rs && cargo build --release --locked

FROM debian:13.6-slim AS base
COPY --from=rust /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/
COPY --from=rust /src/target/release/lastro /usr/local/bin/
COPY --from=web /web/dist /app/web
COPY LICENSE /usr/share/doc/lastro/
ENV ESTATICOS=/app/web
USER 10001:10001
ENTRYPOINT ["lastro"]

# Só o conversor de livros ganha o Poppler (docker compose --profile livros build).
FROM base AS conversor
USER root
RUN apt-get update && apt-get install -y --no-install-recommends poppler-utils && rm -rf /var/lib/apt/lists/*
USER 10001:10001
CMD ["conversor"]

# Só o executor ganha o cliente OpenSSH (docker compose --profile acessos build). O ssh exige o
# usuário no /etc/passwd.
FROM base AS executor
USER root
RUN apt-get update && apt-get install -y --no-install-recommends openssh-client && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --no-create-home --home-dir /nonexistent executor
USER 10001:10001
CMD ["executor"]

# A imagem da API, por último: é a que sai de um `docker build` sem --target.
FROM base
CMD ["servir"]
